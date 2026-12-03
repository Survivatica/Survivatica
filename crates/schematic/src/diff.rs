//! What an edit changed in a [`Structure`], compact enough to keep the whole
//! history of a schematic on disk: the blocks removed, re-stated and added,
//! by position, plus everything else (tile entities, entities, ticks, boxes,
//! metadata) only when it changed.
//!
//! [`StructureDiff::apply`] on the structure the diff was computed from gives
//! back the same content (same block at each position; blocks added by the
//! edit come last).

use std::collections::{BTreeMap, HashMap};

use glam::{DVec3, IVec3};
use litestudio_nbt::{Compound, CompoundExt, List, Tag, tag_id};

use crate::{BlockBox, BlockState, Error, Metadata, Placed, Result, Structure};

/// Format version of [`StructureDiff::to_nbt`].
const FORMAT: i32 = 1;

/// Everything but the blocks, stored whole when an edit changes any of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Extras {
    pub source_boxes: Vec<BlockBox>,
    pub tile_entities: Vec<Placed<IVec3>>,
    pub entities: Vec<Placed<DVec3>>,
    pub block_ticks: Vec<Placed<IVec3>>,
    pub fluid_ticks: Vec<Placed<IVec3>>,
    pub version: i32,
    pub sub_version: Option<i32>,
    pub data_version: i32,
    pub metadata: Metadata,
}

impl Extras {
    fn of(s: &Structure) -> Self {
        Self {
            source_boxes: s.source_boxes.clone(),
            tile_entities: s.tile_entities.clone(),
            entities: s.entities.clone(),
            block_ticks: s.block_ticks.clone(),
            fluid_ticks: s.fluid_ticks.clone(),
            version: s.version,
            sub_version: s.sub_version,
            data_version: s.data_version,
            metadata: s.metadata.clone(),
        }
    }

    fn same_as(&self, s: &Structure) -> bool {
        self.source_boxes == s.source_boxes
            && self.tile_entities == s.tile_entities
            && self.entities == s.entities
            && self.block_ticks == s.block_ticks
            && self.fluid_ticks == s.fluid_ticks
            && self.version == s.version
            && self.sub_version == s.sub_version
            && self.data_version == s.data_version
            && self.metadata == s.metadata
    }
}

/// Blocks changed by an edit, by block id (for statistics).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffSummary {
    pub removed: BTreeMap<String, u64>,
    pub added: BTreeMap<String, u64>,
    /// (old id, new id) → count; a change of properties only keeps the id.
    pub changed: BTreeMap<(String, String), u64>,
}

impl DiffSummary {
    pub fn removed_total(&self) -> u64 {
        self.removed.values().sum()
    }
    pub fn added_total(&self) -> u64 {
        self.added.values().sum()
    }
    pub fn changed_total(&self) -> u64 {
        self.changed.values().sum()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructureDiff {
    /// Palette of the new structure (index 0 is air).
    pub palette: Vec<BlockState>,
    /// Indices of the old structure's blocks that are gone, ascending.
    pub removed: Vec<u32>,
    /// (old index, new state) of blocks whose state changed, ascending.
    pub changed: Vec<(u32, u32)>,
    /// Blocks that were not there before.
    pub added: Vec<(IVec3, u32)>,
    /// `None` when unchanged.
    pub extras: Option<Box<Extras>>,
}

impl StructureDiff {
    /// What turns `old` into `new`.
    pub fn between(old: &Structure, new: &Structure) -> Self {
        let mut at: HashMap<IVec3, u32> = HashMap::with_capacity(new.positions.len());
        for (j, &p) in new.positions.iter().enumerate() {
            at.insert(p, j as u32);
        }
        let mut seen = vec![false; new.positions.len()];
        let (mut removed, mut changed) = (Vec::new(), Vec::new());
        for (i, (&p, &s)) in old.positions.iter().zip(&old.states).enumerate() {
            match at.get(&p) {
                Some(&j) => {
                    seen[j as usize] = true;
                    let n = new.states[j as usize];
                    if old.palette[s as usize] != new.palette[n as usize] {
                        changed.push((i as u32, n));
                    }
                }
                None => removed.push(i as u32),
            }
        }
        let added =
            seen.iter().enumerate().filter(|&(_, &s)| !s).map(|(j, _)| (new.positions[j], new.states[j])).collect();
        let extras = (!Extras::of(old).same_as(new)).then(|| Box::new(Extras::of(new)));
        Self { palette: new.palette.clone(), removed, changed, added, extras }
    }

    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.changed.is_empty() && self.added.is_empty() && self.extras.is_none()
    }

    /// The structure after the edit, from the one before it.
    pub fn apply(&self, old: &Structure) -> Result<Structure> {
        let corrupt = |what: &str| Error::Format(format!("history step does not match the schematic: {what}"));
        let index_of: HashMap<&BlockState, u32> = self.palette.iter().enumerate().map(|(i, b)| (b, i as u32)).collect();
        let kept = old.positions.len().saturating_sub(self.removed.len());
        let mut positions = Vec::with_capacity(kept + self.added.len());
        let mut states = Vec::with_capacity(kept + self.added.len());
        let (mut r, mut c) = (self.removed.iter().peekable(), self.changed.iter().peekable());
        for (i, (&p, &s)) in old.positions.iter().zip(&old.states).enumerate() {
            let i = i as u32;
            if r.next_if(|&&x| x == i).is_some() {
                continue;
            }
            let state = match c.next_if(|&&(x, _)| x == i) {
                Some(&(_, n)) => n,
                None => *index_of.get(&old.palette[s as usize]).ok_or_else(|| corrupt("unknown block state"))?,
            };
            positions.push(p);
            states.push(state);
        }
        if r.next().is_some() || c.next().is_some() {
            return Err(corrupt("block index out of range"));
        }
        for &(p, s) in &self.added {
            positions.push(p);
            states.push(s);
        }
        if states.iter().any(|&s| s == 0 || s as usize >= self.palette.len()) {
            return Err(corrupt("state out of the palette"));
        }
        let e = self.extras.as_deref().cloned().unwrap_or_else(|| Extras::of(old));
        Ok(Structure {
            palette: self.palette.clone(),
            positions,
            states,
            source_boxes: e.source_boxes,
            tile_entities: e.tile_entities,
            entities: e.entities,
            block_ticks: e.block_ticks,
            fluid_ticks: e.fluid_ticks,
            version: e.version,
            sub_version: e.sub_version,
            data_version: e.data_version,
            metadata: e.metadata,
        })
    }

    /// Blocks changed, by id; `old` is the structure the diff applies to.
    pub fn summary(&self, old: &Structure) -> DiffSummary {
        let mut s = DiffSummary::default();
        let old_id = |i: u32| old.palette[old.states[i as usize] as usize].id().to_owned();
        for &i in &self.removed {
            *s.removed.entry(old_id(i)).or_default() += 1;
        }
        for &(_, st) in &self.added {
            *s.added.entry(self.palette[st as usize].id().to_owned()).or_default() += 1;
        }
        for &(i, st) in &self.changed {
            *s.changed.entry((old_id(i), self.palette[st as usize].id().to_owned())).or_default() += 1;
        }
        s
    }

    pub fn to_nbt(&self) -> Compound {
        let mut c = Compound::new();
        c.insert("Format".into(), Tag::Int(FORMAT));
        c.insert("Palette".into(), Tag::List(List::of_compounds(self.palette.iter().map(BlockState::to_nbt))));
        // Ascending indices compress far better as gaps.
        c.insert("Removed".into(), Tag::IntArray(gaps(self.removed.iter().copied())));
        c.insert("ChangedAt".into(), Tag::IntArray(gaps(self.changed.iter().map(|x| x.0))));
        c.insert("ChangedTo".into(), Tag::IntArray(self.changed.iter().map(|x| x.1 as i32).collect()));
        c.insert(
            "Added".into(),
            Tag::IntArray(self.added.iter().flat_map(|(p, s)| [p.x, p.y, p.z, *s as i32]).collect()),
        );
        if let Some(e) = &self.extras {
            c.insert("Extras".into(), Tag::Compound(extras_to_nbt(e)));
        }
        c
    }

    pub fn from_nbt(c: &Compound) -> Result<Self> {
        let format = c.int("Format")?;
        if format != i64::from(FORMAT) {
            return Err(Error::Format(format!("history step format {format} is not supported")));
        }
        let palette = c.list("Palette")?.compounds().map(BlockState::from_nbt).collect::<Result<Vec<_>>>()?;
        let removed = ungaps(int_array(c, "Removed")?);
        let at = ungaps(int_array(c, "ChangedAt")?);
        let to = int_array(c, "ChangedTo")?;
        if at.len() != to.len() {
            return Err(Error::Format("history step: changed blocks don't match".into()));
        }
        let changed = at.into_iter().zip(to.iter().map(|&s| s as u32)).collect();
        let added_raw = int_array(c, "Added")?;
        if added_raw.len() % 4 != 0 {
            return Err(Error::Format("history step: added blocks are truncated".into()));
        }
        let added = added_raw.as_chunks::<4>().0.iter().map(|v| (IVec3::new(v[0], v[1], v[2]), v[3] as u32)).collect();
        let extras = match c.get("Extras") {
            Some(Tag::Compound(e)) => Some(Box::new(extras_from_nbt(e)?)),
            _ => None,
        };
        Ok(Self { palette, removed, changed, added, extras })
    }
}

fn int_array<'a>(c: &'a Compound, key: &str) -> Result<&'a [i32]> {
    match c.req(key)? {
        Tag::IntArray(v) => Ok(v),
        _ => Err(Error::Format(format!("history step: `{key}` must be an int array"))),
    }
}

fn gaps(v: impl Iterator<Item = u32>) -> Vec<i32> {
    let mut last = 0u32;
    v.map(|x| {
        let d = x.wrapping_sub(last);
        last = x;
        d as i32
    })
    .collect()
}

fn ungaps(v: &[i32]) -> Vec<u32> {
    let mut last = 0u32;
    v.iter()
        .map(|&d| {
            last = last.wrapping_add(d as u32);
            last
        })
        .collect()
}

fn placed_list(items: &[Placed<IVec3>]) -> Tag {
    Tag::List(List::of_compounds(items.iter().map(|p| {
        let mut c = Compound::new();
        c.insert("P".into(), Tag::IntArray(vec![p.pos.x, p.pos.y, p.pos.z]));
        c.insert("D".into(), Tag::Compound(p.data.clone()));
        c
    })))
}

fn placed_from(c: &Compound, key: &str) -> Result<Vec<Placed<IVec3>>> {
    c.list(key)?
        .compounds()
        .map(|p| {
            let pos = match int_array(p, "P")? {
                [x, y, z] => IVec3::new(*x, *y, *z),
                _ => return Err(Error::Format("history step: bad position".into())),
            };
            Ok(Placed { pos, data: p.compound("D")?.clone() })
        })
        .collect()
}

fn extras_to_nbt(e: &Extras) -> Compound {
    let mut c = Compound::new();
    c.insert(
        "SourceBoxes".into(),
        Tag::IntArray(
            e.source_boxes.iter().flat_map(|b| [b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z]).collect(),
        ),
    );
    c.insert("TileEntities".into(), placed_list(&e.tile_entities));
    c.insert("BlockTicks".into(), placed_list(&e.block_ticks));
    c.insert("FluidTicks".into(), placed_list(&e.fluid_ticks));
    c.insert(
        "Entities".into(),
        Tag::List(List::of_compounds(e.entities.iter().map(|p| {
            let mut c = Compound::new();
            let pos = [p.pos.x, p.pos.y, p.pos.z].map(Tag::Double).to_vec();
            c.insert("P".into(), Tag::List(List { element_type: tag_id::DOUBLE, items: pos }));
            c.insert("D".into(), Tag::Compound(p.data.clone()));
            c
        }))),
    );
    c.insert("Version".into(), Tag::Int(e.version));
    if let Some(v) = e.sub_version {
        c.insert("SubVersion".into(), Tag::Int(v));
    }
    c.insert("DataVersion".into(), Tag::Int(e.data_version));
    let m = &e.metadata;
    let mut meta = Compound::new();
    meta.insert("Name".into(), Tag::String(m.name.clone()));
    meta.insert("Author".into(), Tag::String(m.author.clone()));
    meta.insert("Description".into(), Tag::String(m.description.clone()));
    meta.insert("TimeCreated".into(), Tag::Long(m.time_created));
    meta.insert("TimeModified".into(), Tag::Long(m.time_modified));
    if let Some(p) = &m.preview {
        meta.insert("Preview".into(), Tag::IntArray(p.clone()));
    }
    meta.insert("Extra".into(), Tag::Compound(m.extra.clone()));
    c.insert("Metadata".into(), Tag::Compound(meta));
    c
}

fn extras_from_nbt(c: &Compound) -> Result<Extras> {
    let boxes = int_array(c, "SourceBoxes")?;
    if boxes.len() % 6 != 0 {
        return Err(Error::Format("history step: bad region boxes".into()));
    }
    let entities = c
        .list("Entities")?
        .compounds()
        .map(|p| {
            let v: Vec<f64> = p.list("P")?.items.iter().filter_map(Tag::as_f64).collect();
            let [x, y, z] = v[..] else { return Err(Error::Format("history step: bad entity position".into())) };
            Ok(Placed { pos: DVec3::new(x, y, z), data: p.compound("D")?.clone() })
        })
        .collect::<Result<Vec<_>>>()?;
    let m = c.compound("Metadata")?;
    let text = |k: &str| m.get(k).and_then(Tag::as_str).unwrap_or_default().to_owned();
    let long = |k: &str| m.get(k).and_then(Tag::as_i64).unwrap_or_default();
    Ok(Extras {
        source_boxes: boxes
            .as_chunks::<6>()
            .0
            .iter()
            .map(|b| BlockBox::new(IVec3::new(b[0], b[1], b[2]), IVec3::new(b[3], b[4], b[5])))
            .collect(),
        tile_entities: placed_from(c, "TileEntities")?,
        entities,
        block_ticks: placed_from(c, "BlockTicks")?,
        fluid_ticks: placed_from(c, "FluidTicks")?,
        version: c.int("Version")? as i32,
        sub_version: c.get("SubVersion").and_then(Tag::as_i64).map(|v| v as i32),
        data_version: c.int("DataVersion")? as i32,
        metadata: Metadata {
            name: text("Name"),
            author: text("Author"),
            description: text("Description"),
            time_created: long("TimeCreated"),
            time_modified: long("TimeModified"),
            preview: match m.get("Preview") {
                Some(Tag::IntArray(v)) => Some(v.clone()),
                _ => None,
            },
            extra: m.get("Extra").and_then(Tag::as_compound).cloned().unwrap_or_default(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn structure(blocks: &[(i32, &str)]) -> Structure {
        let mut palette = vec![BlockState::air()];
        let mut states = Vec::new();
        for (_, id) in blocks {
            let b = BlockState::simple(id);
            let i = palette.iter().position(|p| *p == b).unwrap_or_else(|| {
                palette.push(b);
                palette.len() - 1
            });
            states.push(i as u32);
        }
        Structure {
            palette,
            positions: blocks.iter().map(|&(x, _)| IVec3::new(x, 0, 0)).collect(),
            states,
            source_boxes: vec![BlockBox::new(IVec3::ZERO, IVec3::new(16, 1, 1))],
            tile_entities: Vec::new(),
            entities: Vec::new(),
            block_ticks: Vec::new(),
            fluid_ticks: Vec::new(),
            version: 7,
            sub_version: None,
            data_version: 3953,
            metadata: Metadata::default(),
        }
    }

    /// (x, id) of every block, sorted by x.
    fn content(s: &Structure) -> Vec<(i32, String)> {
        let mut v: Vec<_> =
            s.positions.iter().zip(&s.states).map(|(p, &st)| (p.x, s.palette[st as usize].id().to_owned())).collect();
        v.sort();
        v
    }

    #[test]
    fn removes_changes_and_adds_round_trip() {
        let old = structure(&[(0, "stone"), (1, "dirt"), (2, "stone"), (3, "oak_log"), (4, "dirt")]);
        // Different palette order, one removed, one changed, one added.
        let new = structure(&[(4, "dirt"), (0, "stone"), (2, "glass"), (3, "oak_log"), (9, "gold_block")]);
        let d = StructureDiff::between(&old, &new);
        assert_eq!(d.removed, [1]);
        assert_eq!(d.changed.len(), 1);
        assert_eq!(d.added.len(), 1);
        assert!(d.extras.is_none());
        let rebuilt = d.apply(&old).unwrap();
        assert_eq!(content(&rebuilt), content(&new));

        let s = d.summary(&old);
        assert_eq!(s.removed, BTreeMap::from([("minecraft:dirt".into(), 1)]));
        assert_eq!(s.changed, BTreeMap::from([(("minecraft:stone".into(), "minecraft:glass".into()), 1)]));
        assert_eq!((s.removed_total(), s.added_total(), s.changed_total()), (1, 1, 1));

        let bytes = litestudio_nbt::to_bytes("", &d.to_nbt(), litestudio_nbt::Compression::Gzip).unwrap();
        let (_, back) = litestudio_nbt::from_bytes(&bytes).unwrap();
        assert_eq!(StructureDiff::from_nbt(&back).unwrap(), d);
    }

    #[test]
    fn extras_are_kept_only_when_they_change() {
        let old = structure(&[(0, "stone")]);
        let mut new = old.clone();
        assert!(StructureDiff::between(&old, &new).is_empty());
        new.metadata.name = "renamed".into();
        new.tile_entities.push(Placed { pos: IVec3::ZERO, data: Compound::new() });
        new.entities.push(Placed { pos: DVec3::new(0.5, 1.0, 0.5), data: Compound::new() });
        let d = StructureDiff::between(&old, &new);
        assert!(d.extras.is_some());
        let bytes = litestudio_nbt::to_bytes("", &d.to_nbt(), litestudio_nbt::Compression::Gzip).unwrap();
        let back = StructureDiff::from_nbt(&litestudio_nbt::from_bytes(&bytes).unwrap().1).unwrap();
        let rebuilt = back.apply(&old).unwrap();
        assert_eq!(rebuilt.metadata.name, "renamed");
        assert_eq!(rebuilt.tile_entities, new.tile_entities);
        assert_eq!(rebuilt.entities, new.entities);
    }

    #[test]
    fn a_step_for_another_structure_is_refused() {
        let old = structure(&[(0, "stone"), (1, "dirt")]);
        let new = structure(&[(0, "stone")]);
        let d = StructureDiff::between(&old, &new);
        assert!(d.apply(&structure(&[(0, "stone")])).is_err());
    }
}
