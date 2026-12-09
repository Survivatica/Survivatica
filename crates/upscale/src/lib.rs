//! Smart ×2: double a build in every direction, keeping walls, floors and
//! roofs one block thick, with no hole and as few blocks as possible.
//!
//! How it works (see [`geometry`] for the details):
//! 1. The output lattice has `2n − 1` blocks per axis: output block `2x`
//!    sits on source block `x`, block `2x + 1` between `x` and `x + 1`. Odd
//!    and even builds both keep their symmetry, and a one-block feature in
//!    the middle (a spire, the centre line of a cross) stays one block.
//! 2. Every source block is cut into octants (half-blocks) from its real
//!    shape (slabs, stairs, chests...). At the output scale that is the
//!    exact ×2 of the build.
//! 3. That volume is thinned octant by octant towards its core (thickness
//!    `2t − 1`), never removing an octant whose removal would open a hole or
//!    split the matter: the result is watertight by construction.
//! 4. Each output block becomes the smallest block covering its octants
//!    (full block, slab, stairs) in the material of the source blocks there
//!    (opaque before transparent: what is behind glass stays behind it).
//! 5. Thin connected blocks (fences, walls, panes, bars) count as matter and
//!    stretch to what they touch; small blocks (torches, flowers, carpets,
//!    signs...) are placed once against their support, runs of them (rails,
//!    carpets, ladders, chains...) stay continuous; doors, beds and tall
//!    plants keep their two parts together; fluids fill the doubled volume;
//!    block entities follow their block; beacons keep a 3×3 base.
//! 6. Stairs corners and the arms of fences, panes and walls are recomputed
//!    as the game does when they are placed by hand.
//! 7. Optionally, full opaque blocks buried in other full opaque blocks are
//!    removed (hollow interiors nobody can see).

mod blocks;
mod connect;
mod geometry;
mod out;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};

use litestudio_materials::BlockCatalog;
use litestudio_schematic::nbt::Compound;
use litestudio_schematic::{BlockBox, BlockState, Error, IVec3, Litematic, OutputRegion, Placed, Result, Structure};

pub use blocks::{Cat, classify};

use blocks::{
    FULL, HORIZONTAL, Info, Variants, continuity, is_beacon_base, stairs_octs, support_dir, variants, with_props,
};
use geometry::Octs;
use out::Out;

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Remove full opaque blocks buried in other full opaque blocks.
    pub hollow: bool,
}

/// What the ×2 did, to judge the result.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub source_size: IVec3,
    pub output_size: IVec3,
    pub source_blocks: usize,
    /// Blocks of a plain ×2 on the same lattice (every block doubled).
    pub plain_x2_blocks: usize,
    pub output_blocks: usize,
    /// Octants (eighths of an output block) removed by thinning.
    pub thinned_octants: usize,
    /// Blocks bigger than the octants they had to cover (a full block where a
    /// slab or stairs could not do, or nothing in that material).
    pub rounded_up: usize,
    /// Stairs turned into full blocks because the corner shape the game would
    /// give them opened a gap.
    pub stairs_to_full: usize,
    /// Kept octants left uncovered by the final blocks: 0 means no hole.
    pub uncovered_octants: usize,
    pub small_blocks: usize,
    /// Small blocks moved by one block to stay against their support.
    pub moved_to_support: usize,
    /// Doors, beds and tall plants (kept at their real size).
    pub two_part_blocks: usize,
    pub block_entities: usize,
    /// Entities (item frames, armour stands...) are not copied.
    pub dropped_entities: usize,
    pub hollowed: usize,
    /// Share of blocks whose quarter-turn image is empty (square builds).
    pub quarter_turn_mismatch_source: Option<f64>,
    pub quarter_turn_mismatch_output: Option<f64>,
}

pub struct Output {
    pub litematic: Litematic,
    pub report: Report,
}

struct Src {
    n: IVec3,
    cells: Vec<u32>,
    palette: Vec<BlockState>,
    info: Vec<Info>,
    /// Block entities by position relative to the min corner.
    tiles: HashMap<IVec3, Compound>,
}

impl Src {
    fn inside(&self, p: IVec3) -> bool {
        p.cmpge(IVec3::ZERO).all() && p.cmplt(self.n).all()
    }

    fn get(&self, p: IVec3) -> u32 {
        if self.inside(p) { self.cells[((p.y * self.n.z + p.z) * self.n.x + p.x) as usize] } else { 0 }
    }

    fn state(&self, p: IVec3) -> &BlockState {
        &self.palette[self.get(p) as usize]
    }

    fn info(&self, p: IVec3) -> &Info {
        &self.info[self.get(p) as usize]
    }

    fn unique(&self, p: IVec3) -> bool {
        self.tiles.contains_key(&p) || self.state(p).name() == "beacon"
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Form {
    Full,
    Slab(&'static str),
    Stairs(&'static str, &'static str),
}

/// Output block for a material and a form.
fn make(s: &BlockState, info: &Info, form: Form, v: &Variants, catalog: &BlockCatalog) -> BlockState {
    let name = s.name();
    let is_slab = name.ends_with("_slab");
    let is_stairs = name.ends_with("_stairs");
    match form {
        Form::Full => {
            if info.octs == FULL && !is_stairs {
                s.clone()
            } else if let Some(f) = &v.full {
                catalog.convert(s, f)
            } else if is_slab {
                with_props(s, &[("type", "double")])
            } else if let Some(sl) = &v.slab {
                with_props(&catalog.convert(s, sl), &[("type", "double")])
            } else {
                s.clone()
            }
        }
        Form::Slab(half) => {
            let base = if is_slab { s.clone() } else { catalog.convert(s, v.slab.as_deref().unwrap_or(s.id())) };
            with_props(&base, &[("type", half)])
        }
        Form::Stairs(facing, half) => {
            let base = if is_stairs { s.clone() } else { catalog.convert(s, v.stairs.as_deref().unwrap_or(s.id())) };
            with_props(&base, &[("facing", facing), ("half", half), ("shape", "straight")])
        }
    }
}

/// Full-block version of a block (stairs that must not open a gap).
fn full_version(s: &BlockState, catalog: &BlockCatalog) -> BlockState {
    let info = classify(s, catalog);
    make(s, &info, Form::Full, &variants(s, catalog), catalog)
}

fn out_pos(dims: [usize; 3], i: usize) -> IVec3 {
    IVec3::new((i % dims[0]) as i32, (i / (dims[0] * dims[2])) as i32, (i / dims[0] % dims[2]) as i32)
}

fn quarter_turn_mismatch(dims: IVec3, occupied: impl Fn(IVec3) -> bool) -> Option<f64> {
    if dims.x != dims.z {
        return None;
    }
    let (mut total, mut bad) = (0u64, 0u64);
    for y in 0..dims.y {
        for z in 0..dims.z {
            for x in 0..dims.x {
                let p = IVec3::new(x, y, z);
                if occupied(p) {
                    total += 1;
                    if !occupied(IVec3::new(dims.z - 1 - z, y, x)) {
                        bad += 1;
                    }
                }
            }
        }
    }
    (total > 0).then(|| bad as f64 / total as f64)
}

/// Smart ×2 of a schematic file: one region named after the first source
/// region.
pub fn smart_x2(lit: &Litematic, opts: &Options) -> Result<Output> {
    let st = Structure::from_litematic(lit)?;
    let (result, report) = smart_x2_structure(&st, opts)?;
    let region_name = lit.regions.first().map_or_else(|| "x2".to_owned(), |r| format!("{} x2", r.name));
    let region = OutputRegion {
        name: region_name,
        bounds: result.source_boxes[0],
        blocks: (0..result.states.len() as u32).collect(),
        tile_entities: (0..result.tile_entities.len()).collect(),
        entities: Vec::new(),
        block_ticks: Vec::new(),
        fluid_ticks: Vec::new(),
    };
    let litematic = result.to_litematic(&[region], result.metadata.clone())?;
    Ok(Output { litematic, report })
}

/// Smart ×2 of a loaded structure (the app's open document). The result's
/// min corner is twice the source's content min corner.
pub fn smart_x2_structure(st: &Structure, opts: &Options) -> Result<(Structure, Report)> {
    let catalog = BlockCatalog::embedded();
    let bounds = st.content_bounds().ok_or_else(|| Error::Format("empty schematic".into()))?;
    let n = bounds.size();
    let mut src = Src {
        n,
        cells: vec![0; (n.x * n.y * n.z) as usize],
        palette: st.palette.clone(),
        info: st.palette.iter().map(|s| classify(s, catalog)).collect(),
        tiles: st.tile_entities.iter().map(|t| (t.pos - bounds.min, t.data.clone())).collect(),
    };
    for (p, &s) in st.positions.iter().zip(&st.states) {
        let r = *p - bounds.min;
        src.cells[((r.y * n.z + r.z) * n.x + r.x) as usize] = s;
    }
    let mut report = Report {
        source_size: n,
        source_blocks: st.block_count(),
        dropped_entities: st.entities.len(),
        ..Report::default()
    };
    report.quarter_turn_mismatch_source = quarter_turn_mismatch(n, |p| src.get(p) != 0);

    // 1–2. Exact ×2 at the octant level.
    let nn = 2 * n - IVec3::ONE;
    report.output_size = nn;
    let dims = [nn.x as usize, nn.y as usize, nn.z as usize];
    let mut e = Octs::new(dims);
    for y in 0..nn.y {
        for z in 0..nn.z {
            for x in 0..nn.x {
                let c = IVec3::new(x, y, z);
                let mut bits = 0u8;
                for bit in 0..8u8 {
                    let b = IVec3::new(i32::from(bit & 1), i32::from(bit >> 1 & 1), i32::from(bit >> 2 & 1));
                    let h = c + b;
                    let o = h % 2;
                    let ob = o.x | o.y << 1 | o.z << 2;
                    if src.info(h / 2).octs >> ob & 1 == 1 {
                        bits |= 1 << bit;
                    }
                }
                let i = e.index([x as usize, y as usize, z as usize]);
                e.bits[i] = bits;
            }
        }
    }
    report.plain_x2_blocks = e.bits.iter().filter(|&&b| b != 0).count();

    // 3. Thin towards the core.
    let mut core = geometry::erode(&e);
    // The block sitting on each source block keeps what it has of it: thin
    // sheets (a slab floor, a step) cannot be eaten from their free edges,
    // and slabs and stairs keep their shape where they were.
    // Between blocks, an octant stays when the matter goes on on every side
    // of it along the axes where its block is "between" (two blocks in a
    // row, four around a face, eight around a corner): a floor or a wall
    // stays continuous, a doubled thickness does not.
    for i in 0..core.bits.len() {
        let c = out_pos(dims, i);
        let odd: Vec<usize> = (0..3).filter(|&a| c[a] % 2 == 1).collect();
        for bit in 0..8 {
            if e.bits[i] >> bit & 1 == 0 {
                continue;
            }
            let q = [2 * c.x + (bit & 1), 2 * c.y + (bit >> 1 & 1), 2 * c.z + (bit >> 2 & 1)];
            let all = (0..1u32 << odd.len()).all(|signs| {
                let mut r = q;
                for (k, &a) in odd.iter().enumerate() {
                    r[a] += if signs >> k & 1 == 1 { 2 } else { -2 };
                }
                e.get(r)
            });
            if all {
                core.set(q);
            }
        }
    }
    // Seams: where two pieces only touch along an edge or at a corner (the
    // riser of a step, a diagonal wall), the octants on both sides stay.
    // Thinning alone could unzip such a seam from its open end: the air on
    // both sides already meets there, so the topology would not change,
    // but the seam would become a slit.
    let diagonals: Vec<IVec3> = (-1..=1)
        .flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| IVec3::new(x, y, z))))
        .filter(|d| (d.x != 0) as u8 + (d.y != 0) as u8 + (d.z != 0) as u8 >= 2)
        .collect();
    let mut seams = Vec::new();
    e.for_each(|q| {
        let qv = IVec3::from_array(q);
        let seam = diagonals.iter().any(|&d| {
            if !e.get((qv + d).to_array()) {
                return false;
            }
            // Every octant between the two (sharing the edge or corner) is air.
            (0..8).all(|m: i32| {
                let s = IVec3::new(
                    if m & 1 == 1 { d.x } else { 0 },
                    if m & 2 == 2 { d.y } else { 0 },
                    if m & 4 == 4 { d.z } else { 0 },
                );
                s == IVec3::ZERO || s == d || !e.get((qv + s).to_array())
            })
        });
        if seam {
            seams.push(q);
        }
    });
    for q in seams {
        core.set(q);
    }
    let (kept, thinned) = geometry::thin(&e, &core);
    report.thinned_octants = thinned;
    // 4. Blocks.
    let mut out = Out::new(dims, catalog);
    let mut var_cache: HashMap<u32, Variants> = HashMap::new();
    let mut tiles: Vec<Placed<IVec3>> = Vec::new();
    let scx = n.x - 1;
    let scz = n.z - 1;
    for (i, &pat) in kept.bits.iter().enumerate() {
        if pat == 0 {
            continue;
        }
        let c = out.pos(i);
        if c.x % 2 == 0 && c.y % 2 == 0 && c.z % 2 == 0 && src.unique(c / 2) {
            let sp = c / 2;
            out.set(c, &src.state(sp).clone(), catalog);
            if let Some(t) = src.tiles.get(&sp) {
                tiles.push(Placed { pos: c, data: t.clone() });
            }
            continue;
        }
        // Source blocks under the kept octants, best first.
        let mut cands: Vec<(u32, u32, IVec3)> = Vec::new();
        for bit in 0..8u8 {
            if pat >> bit & 1 == 0 {
                continue;
            }
            let b = IVec3::new(i32::from(bit & 1), i32::from(bit >> 1 & 1), i32::from(bit >> 2 & 1));
            let sp = (c + b) / 2;
            let p = src.get(sp);
            match cands.iter_mut().find(|k| k.0 == p) {
                Some(k) => k.1 += 1,
                None => cands.push((p, 1, sp)),
            }
        }
        let rank = |&(p, count, sp): &(u32, u32, IVec3)| {
            let info = &src.info[p as usize];
            let prio = if src.unique(sp) {
                1
            } else {
                match info.cat {
                    Cat::Line => 4,
                    Cat::Solid if info.opaque => 3,
                    Cat::Solid => 2,
                    _ => 0,
                }
            };
            let far = (2 * sp.x - scx).pow(2) + (2 * sp.z - scz).pow(2);
            (prio, count, sp.y, far, std::cmp::Reverse(p))
        };
        let Some(best) = cands.iter().max_by_key(|k| rank(k)) else { continue };
        let (p, _, _) = *best;
        let s = src.palette[p as usize].clone();
        let info = src.info[p as usize];
        if info.cat == Cat::Line {
            out.set(c, &s, catalog);
            continue;
        }
        let v = var_cache.entry(p).or_insert_with(|| variants(&s, catalog)).clone();
        let mut form = Form::Full;
        let mut mask = FULL;
        if pat != FULL {
            let slab = s.name().ends_with("_slab") || v.slab.is_some();
            let stairs = s.name().ends_with("_stairs") || v.stairs.is_some();
            let mut options: Vec<(u8, Form)> = Vec::new();
            if slab {
                options.push((blocks::LOW, Form::Slab("bottom")));
                options.push((blocks::HIGH, Form::Slab("top")));
            }
            if stairs {
                for half in ["bottom", "top"] {
                    for f in HORIZONTAL {
                        options.push((stairs_octs(f, half, "straight"), Form::Stairs(f, half)));
                    }
                }
            }
            // Ties between stairs: the source's own facing, then the one
            // turned away from the centre (the same choice on both sides of
            // a symmetric build).
            let own_facing = s.prop("facing");
            let outward = |fc: &str| {
                let v = blocks::dir_vec(fc).unwrap_or(IVec3::ZERO);
                v.x * (2 * c.x - (nn.x - 1)) + v.z * (2 * c.z - (nn.z - 1))
            };
            if let Some(&(m, f)) = options.iter().filter(|(m, _)| m & pat == pat).min_by_key(|(m, f)| {
                let (other_facing, out) = match f {
                    Form::Stairs(fc, _) => (Some(*fc) != own_facing, -outward(fc)),
                    _ => (false, 0),
                };
                (m.count_ones(), other_facing, out)
            }) {
                form = f;
                mask = m;
            }
        }
        if mask != pat {
            report.rounded_up += 1;
        }
        let state = make(&s, &info, form, &v, catalog);
        out.set(c, &state, catalog);
    }

    let solid = |out: &Out, p: IVec3| matches!(out.info_at(p).cat, Cat::Solid | Cat::Line);
    let settle = |out: &Out, o: IVec3, d: Option<IVec3>| -> IVec3 {
        if let Some(d) = d
            && !solid(out, o + d)
            && out.get(o + d) == 0
            && solid(out, o + 2 * d)
        {
            return o + d;
        }
        o
    };

    // 5. Two-part blocks, small blocks, fluids.
    let mut placed: HashMap<IVec3, IVec3> = HashMap::new();
    for y in 0..n.y {
        for z in 0..n.z {
            for x in 0..n.x {
                let sp = IVec3::new(x, y, z);
                let cat = src.info(sp).cat;
                let s = src.state(sp).clone();
                match cat {
                    Cat::Multi => {
                        let (second, up) = if s.name().ends_with("_bed") {
                            if s.prop("part") == Some("head") {
                                continue;
                            }
                            let f = s.prop("facing").and_then(blocks::dir_vec).unwrap_or(IVec3::NEG_Z);
                            (f, with_props(&s, &[("part", "head")]))
                        } else {
                            if s.prop("half") == Some("upper") {
                                continue;
                            }
                            (IVec3::Y, with_props(&s, &[("half", "upper")]))
                        };
                        let other = src.state(sp + second);
                        let other = if other.id() == s.id() { other.clone() } else { up };
                        let o = settle(&out, 2 * sp, Some(IVec3::NEG_Y));
                        if o != 2 * sp {
                            report.moved_to_support += 1;
                        }
                        if out.get(o) != 0 || out.get(o + second) != 0 {
                            continue;
                        }
                        out.set(o, &s, catalog);
                        out.set(o + second, &other, catalog);
                        report.two_part_blocks += 1;
                        for (from, to) in [(sp, o), (sp + second, o + second)] {
                            if let Some(t) = src.tiles.get(&from) {
                                tiles.push(Placed { pos: to, data: t.clone() });
                            }
                        }
                    }
                    Cat::Decor => {
                        let o = settle(&out, 2 * sp, support_dir(&s));
                        if out.get(o) != 0 {
                            continue;
                        }
                        if o != 2 * sp {
                            report.moved_to_support += 1;
                        }
                        out.set(o, &s, catalog);
                        report.small_blocks += 1;
                        placed.insert(sp, o);
                        if let Some(t) = src.tiles.get(&sp) {
                            tiles.push(Placed { pos: o, data: t.clone() });
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    // Runs of small blocks stay continuous.
    let mut fills: Vec<(IVec3, BlockState)> = Vec::new();
    for (&sp, &o) in &placed {
        let s = src.state(sp);
        let dirs = continuity(s);
        for &d in dirs {
            let sq = sp + d;
            if src.state(sq).id() == s.id() && placed.get(&sq) == Some(&(o + 2 * d)) {
                fills.push((o + d, s.clone()));
            }
        }
        if dirs.contains(&IVec3::X) && dirs.contains(&IVec3::Z) && !dirs.contains(&IVec3::Y) {
            let corner = [IVec3::X, IVec3::Z, IVec3::X + IVec3::Z];
            if corner.iter().all(|&d| src.state(sp + d).id() == s.id() && placed.get(&(sp + d)) == Some(&(o + 2 * d))) {
                fills.push((o + IVec3::X + IVec3::Z, s.clone()));
            }
        }
    }
    for (p, s) in fills {
        if out.get(p) == 0 {
            out.set(p, &s, catalog);
        }
    }
    // Fluids fill the doubled volume.
    for i in 0..out.cells.len() {
        if out.cells[i] != 0 {
            continue;
        }
        let c = out.pos(i);
        let mut best: Option<(u32, u32)> = None;
        let mut counts: Vec<(u32, u32)> = Vec::new();
        for bit in 0..8u8 {
            let b = IVec3::new(i32::from(bit & 1), i32::from(bit >> 1 & 1), i32::from(bit >> 2 & 1));
            let p = src.get((c + b) / 2);
            if src.info[p as usize].cat == Cat::Fluid {
                match counts.iter_mut().find(|k| k.0 == p) {
                    Some(k) => k.1 += 1,
                    None => counts.push((p, 1)),
                }
            }
        }
        if counts.iter().map(|k| k.1).sum::<u32>() >= 4 {
            best = counts.iter().copied().max_by_key(|k| k.1);
        }
        if let Some((p, _)) = best {
            let s = src.palette[p as usize].clone();
            out.set(c, &s, catalog);
        }
    }
    // Beacons keep a 3×3 base right under them.
    for y in 0..n.y {
        for z in 0..n.z {
            for x in 0..n.x {
                let sp = IVec3::new(x, y, z);
                if src.state(sp).name() != "beacon" || !is_beacon_base(src.state(sp - IVec3::Y).name()) {
                    continue;
                }
                let base = src.state(sp - IVec3::Y).clone();
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        out.set(2 * sp + IVec3::new(dx, -1, dz), &base, catalog);
                    }
                }
            }
        }
    }

    // 6. States that depend on the neighbours. Stairs whose corner shape
    // would uncover a kept octant become full blocks.
    for _ in 0..8 {
        let stairs = connect::shape_stairs(&mut out, catalog);
        let bad: Vec<IVec3> = stairs
            .into_iter()
            .filter(|&p| {
                let k = kept.bits[out.idx(p)];
                out.info_at(p).octs & k != k
            })
            .collect();
        if bad.is_empty() {
            break;
        }
        for p in bad {
            let f = full_version(out.state(p), catalog);
            out.set(p, &f, catalog);
            report.stairs_to_full += 1;
        }
    }
    connect::connect_lines(&mut out, catalog);

    // Check: every kept octant is covered by the final blocks.
    report.uncovered_octants = (0..out.cells.len())
        .map(|i| {
            let info = &out.info[out.cells[i] as usize];
            let m = if info.cat == Cat::Line { FULL } else { info.octs };
            (kept.bits[i] & !m).count_ones() as usize
        })
        .sum();

    // 7. Hollow.
    let tile_pos: HashSet<IVec3> = tiles.iter().map(|t| t.pos).collect();
    if opts.hollow {
        let full_opaque = |out: &Out, p: IVec3| {
            let info = out.info_at(p);
            info.cat == Cat::Solid && info.opaque && info.octs == FULL
        };
        let mut remove = Vec::new();
        for i in 0..out.cells.len() {
            let p = out.pos(i);
            if out.cells[i] == 0 || !full_opaque(&out, p) || tile_pos.contains(&p) {
                continue;
            }
            let buried = (-1..=1).all(|dy| {
                (-1..=1).all(|dz| {
                    (-1..=1).all(|dx| {
                        let q = p + IVec3::new(dx, dy, dz);
                        out.inside(q) && full_opaque(&out, q)
                    })
                })
            });
            if buried {
                remove.push(i);
            }
        }
        report.hollowed = remove.len();
        for i in remove {
            out.cells[i] = 0;
        }
    }

    report.output_blocks = out.non_air();
    report.block_entities = tiles.len();
    report.quarter_turn_mismatch_output = quarter_turn_mismatch(nn, |p| out.get(p) != 0);

    // Write.
    let out_min = 2 * bounds.min;
    let mut positions = Vec::with_capacity(report.output_blocks);
    let mut states = Vec::with_capacity(report.output_blocks);
    for (i, &s) in out.cells.iter().enumerate() {
        if s != 0 {
            positions.push(out_min + out.pos(i));
            states.push(s);
        }
    }
    let box_ = BlockBox::from_min_size(out_min, nn);
    let mut metadata = st.metadata.clone();
    metadata.name = format!("{} x2", metadata.name).trim().to_owned();
    let tile_entities: Vec<Placed<IVec3>> =
        tiles.into_iter().map(|t| Placed { pos: out_min + t.pos, data: t.data }).collect();
    let result = Structure {
        palette: out.palette.clone(),
        positions,
        states,
        source_boxes: vec![box_],
        tile_entities,
        entities: Vec::new(),
        block_ticks: Vec::new(),
        fluid_ticks: Vec::new(),
        version: st.version,
        sub_version: st.sub_version,
        data_version: st.data_version,
        metadata,
    };
    Ok((result, report))
}
