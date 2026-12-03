//! Rules → plan: for every block type of a schematic, what it becomes and why.
//!
//! Rules run in a fixed order, each on the result of the previous one:
//! 1. manual choices (replace by / keep as is) — final, nothing else touches them;
//! 2. decorative variants folded into their base block;
//! 3. family consolidation (keep a few woods, colours, stones...);
//! 4. rare blocks: types used fewer than N times become the most similar
//!    block of the same form that stays in the list.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::class::Class;
use crate::color::{Lab, max_distance, similarity};
use crate::family::{Family, FamilyId, families};
use crate::variants::{Variant, fold};

pub const AIR: &str = "minecraft:air";

/// Manual choice for one block type.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Override {
    /// Never replace this block.
    Keep,
    /// Replace by this block (`minecraft:air` removes it).
    Replace(String),
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct VariantRule {
    pub enabled: bool,
    pub variants: BTreeSet<Variant>,
}

impl Default for VariantRule {
    fn default() -> Self {
        Self { enabled: false, variants: Variant::ALL.into_iter().filter(|v| v.default_on()).collect() }
    }
}

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FamilyRule {
    pub enabled: bool,
    /// Material keys to keep; the others move to the closest kept one.
    pub keep: BTreeSet<String>,
    /// Forced destination per source material (must be kept).
    pub targets: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct RareRule {
    pub enabled: bool,
    /// Types with fewer blocks than this are replaced.
    pub threshold: u64,
    /// Minimum colour similarity (0..=1) of a substitute.
    pub min_similarity: f32,
    /// Rare types may also merge into other rare types (the most used one
    /// absorbs the others) when no common block fits.
    pub merge_rare: bool,
}

impl Default for RareRule {
    fn default() -> Self {
        Self { enabled: false, threshold: 200, min_similarity: 0.75, merge_rare: true }
    }
}

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    pub overrides: BTreeMap<String, Override>,
    pub variants: VariantRule,
    pub families: BTreeMap<FamilyId, FamilyRule>,
    pub rare: RareRule,
}

impl Config {
    pub fn family(&self, id: FamilyId) -> FamilyRule {
        self.families.get(&id).cloned().unwrap_or_default()
    }

    /// Any automatic rule enabled.
    pub fn any_rule(&self) -> bool {
        self.variants.enabled || self.rare.enabled || self.families.values().any(|f| f.enabled)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Rule {
    Manual,
    Variant,
    Family(FamilyId),
    Rare,
}

/// Why a block type is not replaced although a rule looked at it.
#[derive(Debug, Clone, PartialEq)]
pub enum Note {
    /// The user chose to keep it.
    Kept,
    /// Rare, but functional or of a special form: never replaced automatically.
    Protected,
    /// Its family moves it, but no kept material has this shape.
    NoEquivalent(FamilyId),
    /// Rare, but no block of the same form is similar enough.
    NoSimilar { nearest: Option<(String, f32)> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub source: String,
    pub count: u64,
    /// `None`: unchanged.
    pub target: Option<String>,
    /// Rule that decided the final target.
    pub rule: Option<Rule>,
    /// Every step from the source to the target.
    pub steps: Vec<(Rule, String)>,
    /// Colour similarity between source and target (0..=1).
    pub similarity: Option<f32>,
    pub note: Option<Note>,
}

impl Row {
    pub fn changed(&self) -> bool {
        self.target.is_some()
    }

    /// What this type ends up as.
    pub fn result(&self) -> &str {
        self.target.as_deref().unwrap_or(&self.source)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaterialUsage {
    pub key: &'static str,
    pub blocks: u64,
    /// Distinct block types of this material.
    pub types: usize,
    /// Material that receives most of its blocks when it is not kept.
    pub target: Option<&'static str>,
    /// Blocks left unchanged because no kept material has their shape.
    pub unmatched: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FamilyUsage {
    pub family: FamilyId,
    /// Every material of the family, in family order (unused ones with 0 blocks).
    pub materials: Vec<MaterialUsage>,
}

impl FamilyUsage {
    pub fn used(&self) -> impl Iterator<Item = &MaterialUsage> {
        self.materials.iter().filter(|m| m.blocks > 0)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    /// One row per block type, most used first.
    pub rows: Vec<Row>,
    pub families: Vec<FamilyUsage>,
    pub types_before: usize,
    pub types_after: usize,
    pub blocks_total: u64,
    pub blocks_changed: u64,
}

impl Plan {
    /// Source id → target id for every replaced type.
    pub fn mapping(&self) -> HashMap<String, String> {
        self.rows.iter().filter_map(|r| r.target.clone().map(|t| (r.source.clone(), t))).collect()
    }

    /// Final block types: (id, blocks, indices of the rows merged into it), most used first.
    pub fn result(&self) -> Vec<(String, u64, Vec<usize>)> {
        let mut by_id: HashMap<&str, (u64, Vec<usize>)> = HashMap::new();
        for (i, r) in self.rows.iter().enumerate() {
            if r.result() == AIR {
                continue;
            }
            let e = by_id.entry(r.result()).or_default();
            e.0 += r.count;
            e.1.push(i);
        }
        let mut v: Vec<_> = by_id.into_iter().map(|(id, (n, rows))| (id.to_owned(), n, rows)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }

    /// Types replaced by each rule.
    pub fn changed_by(&self, rule: Rule) -> usize {
        self.rows.iter().filter(|r| r.rule == Some(rule)).count()
    }

    pub fn family(&self, id: FamilyId) -> Option<&FamilyUsage> {
        self.families.iter().find(|f| f.family == id)
    }
}

/// Lab colours of block ids, computed once.
pub struct Colors<'a> {
    rgb: &'a dyn Fn(&str) -> [u8; 3],
    cache: HashMap<String, Lab>,
}

impl<'a> Colors<'a> {
    pub fn new(rgb: &'a dyn Fn(&str) -> [u8; 3]) -> Self {
        Self { rgb, cache: HashMap::new() }
    }

    pub fn lab(&mut self, id: &str) -> Lab {
        if let Some(l) = self.cache.get(id) {
            return *l;
        }
        let l = Lab::from_srgb((self.rgb)(id));
        self.cache.insert(id.to_owned(), l);
        l
    }

    pub fn distance(&mut self, a: &str, b: &str) -> f32 {
        let (a, b) = (self.lab(a), self.lab(b));
        a.distance(b)
    }

    pub fn similarity(&mut self, a: &str, b: &str) -> f32 {
        similarity(self.distance(a, b))
    }
}

/// Kept material a source material moves to for `shape`.
/// Shapes of a consistent family that do not look like its main block.
const OWN_TEXTURE_SHAPES: &[&str] = &["log", "wood", "stripped_log", "stripped_wood"];

fn family_target(fam: &Family, rule: &FamilyRule, source: usize, shape: &str, colors: &mut Colors) -> Option<usize> {
    let src = &fam.materials[source];
    let kept: Vec<usize> = (0..fam.materials.len()).filter(|&i| rule.keep.contains(fam.materials[i].key)).collect();
    if let Some(forced) = rule.targets.get(src.key)
        && let Some(&k) = kept.iter().find(|&&k| fam.materials[k].key == forced)
        && fam.materials[k].block(shape).is_some()
    {
        return Some(k);
    }
    // Shapes drawn with their own texture (bark, stripped wood) are matched
    // on that texture: oak bark is closer to spruce bark although oak planks
    // are closer to birch planks. The other shapes of a consistent family
    // share the main texture and follow it together.
    let own_texture = !fam.consistent || OWN_TEXTURE_SHAPES.contains(&shape);
    let reference = |m: &crate::family::Material| -> String {
        if own_texture {
            m.block(shape).unwrap_or(m.representative()).to_owned()
        } else {
            m.representative().to_owned()
        }
    };
    let from = reference(src);
    let mut ranked: Vec<(f32, usize)> =
        kept.iter().map(|&k| (colors.distance(&from, &reference(&fam.materials[k])), k)).collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    ranked.into_iter().map(|(_, k)| k).find(|&k| fam.materials[k].block(shape).is_some())
}

/// Compute the plan for `inventory` (block id → number of blocks; air ignored).
/// `rgb` gives a representative colour for any block id.
pub fn compute(inventory: &[(String, u64)], config: &Config, rgb: &dyn Fn(&str) -> [u8; 3]) -> Plan {
    let fams = families();
    let mut colors = Colors::new(rgb);
    let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
    for (id, n) in inventory {
        if id != AIR && *n > 0 {
            *counts.entry(id.as_str()).or_default() += n;
        }
    }
    let variants: Vec<Variant> =
        if config.variants.enabled { config.variants.variants.iter().copied().collect() } else { Vec::new() };

    struct Work {
        source: String,
        count: u64,
        current: String,
        steps: Vec<(Rule, String)>,
        note: Option<Note>,
        /// Manual decision: the rare rule must not touch it.
        fixed: bool,
    }

    // 1–3: manual, variants, families.
    let mut usage: HashMap<(FamilyId, usize), (u64, HashSet<String>)> = HashMap::new();
    let mut work: Vec<Work> = Vec::with_capacity(counts.len());
    for (&id, &count) in &counts {
        let mut w =
            Work { source: id.to_owned(), count, current: id.to_owned(), steps: Vec::new(), note: None, fixed: false };
        match config.overrides.get(id) {
            Some(Override::Keep) => {
                w.note = Some(Note::Kept);
                w.fixed = true;
            }
            Some(Override::Replace(t)) if t != id => {
                w.steps.push((Rule::Manual, t.clone()));
                w.current = t.clone();
                w.fixed = true;
            }
            _ => {
                if let Some(base) = fold(id, &variants) {
                    w.steps.push((Rule::Variant, base.clone()));
                    w.current = base;
                }
                if let Some(m) = fams.membership(&w.current) {
                    let e = usage.entry((m.family, m.material)).or_default();
                    e.0 += count;
                    e.1.insert(w.current.clone());
                    let rule = config.family(m.family);
                    let fam = fams.get(m.family);
                    if rule.enabled && !rule.keep.is_empty() && !rule.keep.contains(fam.materials[m.material].key) {
                        match family_target(fam, &rule, m.material, m.shape, &mut colors) {
                            Some(k) => {
                                let t = fam.materials[k].block(m.shape).expect("target has the shape").to_owned();
                                w.steps.push((Rule::Family(m.family), t.clone()));
                                w.current = t;
                            }
                            None => w.note = Some(Note::NoEquivalent(m.family)),
                        }
                    }
                }
            }
        }
        work.push(w);
    }

    // 4: rare blocks.
    let mut redirect: HashMap<String, String> = HashMap::new();
    let mut rare_notes: HashMap<String, Note> = HashMap::new();
    if config.rare.enabled {
        let mut alive: HashMap<String, u64> = HashMap::new();
        for w in &work {
            *alive.entry(w.current.clone()).or_default() += w.count;
        }
        alive.remove(AIR);
        let protected: HashSet<&str> = work.iter().filter(|w| w.fixed).map(|w| w.current.as_str()).collect();
        let mut order: Vec<(String, u64)> = alive.iter().map(|(k, v)| (k.clone(), *v)).collect();
        order.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        let mut classes: HashMap<String, Class> = HashMap::new();
        let mut class = |id: &str| *classes.entry(id.to_owned()).or_insert_with(|| Class::of(id));
        let limit = max_distance(config.rare.min_similarity);
        // Types already merged into each alive type (directly or not): a
        // type that absorbed others takes them along when it moves, so its
        // substitute must be close enough to all of them.
        let mut absorbed: HashMap<String, Vec<String>> = HashMap::new();
        for (r, _) in order {
            let n = alive[&r];
            if n >= config.rare.threshold || protected.contains(r.as_str()) {
                continue;
            }
            let cr = class(&r);
            if !cr.substitutable() {
                rare_notes.insert(r.clone(), Note::Protected);
                continue;
            }
            let group = absorbed.remove(&r).unwrap_or_default();
            let mut best: Option<(f32, u64, String)> = None;
            for (c, &m) in &alive {
                // Common blocks, blocks that stay anyway (manual choices), or
                // with merging, a rare block at least as used as this one.
                let stays = m >= config.rare.threshold || protected.contains(c.as_str());
                if *c == r || !(stays || (config.rare.merge_rare && m >= n)) {
                    continue;
                }
                let cc = class(c);
                if !cr.accepts(&cc) || !group.iter().all(|g| class(g).accepts(&cc)) {
                    continue;
                }
                // Distance to the farthest of the types that would move.
                let mut d = colors.distance(&r, c) + cr.penalty(&cc);
                for g in &group {
                    d = d.max(colors.distance(g, c) + class(g).penalty(&cc));
                }
                let better = match &best {
                    None => true,
                    Some((bd, bm, bc)) => d < *bd || (d == *bd && (m > *bm || (m == *bm && c < bc))),
                };
                if better {
                    best = Some((d, m, c.clone()));
                }
            }
            match best {
                Some((d, _, c)) if d <= limit => {
                    *alive.get_mut(&c).expect("candidate is alive") += n;
                    alive.remove(&r);
                    let into = absorbed.entry(c.clone()).or_default();
                    into.extend(group);
                    into.push(r.clone());
                    redirect.insert(r, c);
                }
                other => {
                    let nearest = other.map(|(d, _, c)| (c, similarity(d)));
                    rare_notes.insert(r, Note::NoSimilar { nearest });
                }
            }
        }
    }
    // Redirects always point to a type still alive, and a redirected type
    // leaves `alive` for good: chains end, there are no cycles.
    let resolve = |id: &str| -> Option<String> {
        let mut cur = redirect.get(id)?;
        while let Some(next) = redirect.get(cur) {
            cur = next;
        }
        Some(cur.clone())
    };

    // Rows.
    let mut targets: HashMap<(FamilyId, usize), HashMap<usize, u64>> = HashMap::new();
    let mut unmatched: HashMap<(FamilyId, usize), u64> = HashMap::new();
    let mut rows: Vec<Row> = Vec::with_capacity(work.len());
    for mut w in work {
        if !w.fixed
            && let Some(t) = resolve(&w.current)
        {
            w.steps.push((Rule::Rare, t.clone()));
            w.current = t;
        }
        let rare_note = rare_notes.get(&w.current).cloned();
        let note = w.note.clone().or(rare_note);
        // Family usage: where each source material goes.
        let before_family =
            w.steps.iter().take_while(|(r, _)| *r == Rule::Variant).last().map_or(&w.source, |(_, t)| t);
        if !w.fixed
            && let Some(m) = fams.membership(before_family)
        {
            if let Some((_, t)) = w.steps.iter().find(|(r, _)| matches!(r, Rule::Family(_)))
                && let Some(tm) = fams.membership(t)
            {
                *targets.entry((m.family, m.material)).or_default().entry(tm.material).or_default() += w.count;
            }
            if matches!(w.note, Some(Note::NoEquivalent(_))) {
                *unmatched.entry((m.family, m.material)).or_default() += w.count;
            }
        }
        let changed = w.current != w.source;
        let target = changed.then(|| w.current.clone());
        let similarity = target.as_deref().filter(|t| *t != AIR).map(|t| colors.similarity(&w.source, t));
        rows.push(Row {
            rule: if changed { w.steps.last().map(|s| s.0) } else { None },
            steps: if changed { w.steps } else { Vec::new() },
            source: w.source,
            count: w.count,
            target,
            similarity,
            note: if changed && !matches!(note, Some(Note::NoEquivalent(_))) { None } else { note },
        });
    }
    rows.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.source.cmp(&b.source)));

    let families = fams
        .list
        .iter()
        .map(|f| FamilyUsage {
            family: f.id,
            materials: f
                .materials
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    let (blocks, types) = usage.get(&(f.id, i)).map_or((0, 0), |(n, t)| (*n, t.len()));
                    let target = targets
                        .get(&(f.id, i))
                        .and_then(|t| t.iter().max_by_key(|(k, n)| (**n, std::cmp::Reverse(**k))))
                        .map(|(k, _)| f.materials[*k].key);
                    MaterialUsage {
                        key: m.key,
                        blocks,
                        types,
                        target,
                        unmatched: unmatched.get(&(f.id, i)).copied().unwrap_or(0),
                    }
                })
                .collect(),
        })
        .collect();

    let blocks_total = rows.iter().map(|r| r.count).sum();
    let blocks_changed = rows.iter().filter(|r| r.changed()).map(|r| r.count).sum();
    let types_after = rows.iter().map(Row::result).filter(|t| *t != AIR).collect::<HashSet<_>>().len();
    Plan { types_before: rows.len(), types_after, blocks_total, blocks_changed, families, rows }
}

/// Blocks from `pool` that could replace `source` (same form, light...),
/// most similar first, with their similarity.
pub fn suggestions<'p>(
    source: &str,
    pool: impl IntoIterator<Item = &'p str>,
    rgb: &dyn Fn(&str) -> [u8; 3],
) -> Vec<(String, f32)> {
    let mut colors = Colors::new(rgb);
    let class = Class::of(source);
    let mut v: Vec<(String, f32)> = pool
        .into_iter()
        .filter(|c| *c != source && *c != AIR)
        .filter(|c| {
            let other = Class::of(c);
            // Special blocks: same form is enough (the user decides).
            if class.substitutable() { class.accepts(&other) } else { class.form == other.form && !other.functional }
        })
        .map(|c| (c.to_owned(), similarity(colors.distance(source, c) + class.penalty(&Class::of(c)))))
        .collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

/// Ready-made settings, from gentle to aggressive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Light,
    Balanced,
    Strong,
}

impl Preset {
    pub const ALL: [Preset; 3] = [Preset::Light, Preset::Balanced, Preset::Strong];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Light => "Light",
            Preset::Balanced => "Balanced",
            Preset::Strong => "Aggressive",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Preset::Light => "Cracked, mossy, stripped and chiseled variants, very rare blocks (fewer than 64).",
            Preset::Balanced => {
                "+ up to 2 kinds of wood and of leaves, up to 3 glass colors, rare blocks (fewer than 200) replaced when a similar one exists."
            }
            Preset::Strong => {
                "+ one kind of wood and of leaves, up to 6 stones and 6 colors, every variant, rare threshold 500."
            }
        }
    }

    /// (family, materials kept) for this preset.
    fn families(self) -> &'static [(FamilyId, usize)] {
        match self {
            Preset::Light => &[],
            Preset::Balanced => &[(FamilyId::Wood, 2), (FamilyId::Leaves, 2), (FamilyId::Glass, 3)],
            Preset::Strong => &[
                (FamilyId::Wood, 1),
                (FamilyId::Leaves, 1),
                (FamilyId::Stone, 6),
                (FamilyId::Colors, 6),
                (FamilyId::Glass, 2),
            ],
        }
    }
}

/// Settings for a preset, keeping the most used materials of each family.
/// Manual choices of `current` are kept.
pub fn preset(level: Preset, inventory: &[(String, u64)], current: &Config, rgb: &dyn Fn(&str) -> [u8; 3]) -> Config {
    let mut c = Config { overrides: current.overrides.clone(), ..Config::default() };
    c.variants.enabled = true;
    if level == Preset::Strong {
        c.variants.variants = Variant::ALL.into_iter().collect();
    }
    c.rare = RareRule {
        enabled: true,
        threshold: match level {
            Preset::Light => 64,
            Preset::Balanced => 200,
            Preset::Strong => 500,
        },
        min_similarity: match level {
            Preset::Light => 0.85,
            Preset::Balanced => 0.75,
            Preset::Strong => 0.6,
        },
        merge_rare: true,
    };
    // Material usage after the variants of this preset.
    let usage = compute(inventory, &Config { rare: RareRule::default(), families: BTreeMap::new(), ..c.clone() }, rgb);
    for &(family, keep) in level.families() {
        if let Some(u) = usage.family(family) {
            let mut used: Vec<&MaterialUsage> = u.used().collect();
            if used.len() <= keep {
                continue;
            }
            used.sort_by(|a, b| b.blocks.cmp(&a.blocks).then(a.key.cmp(b.key)));
            let rule = FamilyRule {
                enabled: true,
                keep: used.iter().take(keep).map(|m| m.key.to_owned()).collect(),
                targets: BTreeMap::new(),
            };
            c.families.insert(family, rule);
        }
    }
    c
}
