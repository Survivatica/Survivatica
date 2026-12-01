use std::collections::{HashMap, HashSet};

use glam::{DVec3, IVec3};
use litestudio_nbt::{Compound, CompoundExt, List, Tag, tag_id};

use crate::{BlockBox, BlockState, Error, Litematic, Metadata, Region, Result};

/// Something attached to an absolute position (tile entity, scheduled tick...).
#[derive(Debug, Clone, PartialEq)]
pub struct Placed<T> {
    pub pos: T,
    pub data: Compound,
}

/// All non-air blocks of a schematic, in schematic coordinates, stored as a
/// structure of arrays: `positions[i]` holds `palette[states[i]]`.
///
/// This is the representation shared by the splitter and the viewer. Once
/// built it holds 16 bytes per non-air block, however much air the source
/// regions contain (loading a [`Litematic`] still needs a palette index per
/// voxel, air included, while it is in memory).
#[derive(Debug, Clone)]
pub struct Structure {
    /// Global palette; index 0 is always air and never referenced by `states`.
    pub palette: Vec<BlockState>,
    pub positions: Vec<IVec3>,
    pub states: Vec<u32>,
    /// Bounds of the source regions (air included).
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

/// A region to write: a box plus the indices of what it contains.
#[derive(Debug, Clone)]
pub struct OutputRegion {
    pub name: String,
    pub bounds: BlockBox,
    /// Indices into `Structure::positions/states`.
    pub blocks: Vec<u32>,
    pub tile_entities: Vec<usize>,
    pub entities: Vec<usize>,
    pub block_ticks: Vec<usize>,
    pub fluid_ticks: Vec<usize>,
}

impl Structure {
    pub fn block_count(&self) -> usize {
        self.states.len()
    }

    /// Union of the source region boxes.
    pub fn bounds(&self) -> Option<BlockBox> {
        self.source_boxes.iter().copied().reduce(|a, b| a.union(&b))
    }

    /// Bounds of the non-air blocks only.
    pub fn content_bounds(&self) -> Option<BlockBox> {
        BlockBox::enclosing(self.positions.iter().copied())
    }

    pub fn from_litematic(lit: &Litematic) -> Result<Self> {
        let mut palette = vec![BlockState::air()];
        let mut index_of: HashMap<BlockState, u32> = HashMap::from([(BlockState::air(), 0)]);
        // Upper bound on the blocks kept: overlapping regions are merged later.
        let total: usize = lit.regions.iter().map(Region::non_air_count).sum();
        let mut positions = Vec::with_capacity(total);
        let mut states = Vec::with_capacity(total);
        let mut s = Self {
            palette: Vec::new(),
            positions: Vec::new(),
            states: Vec::new(),
            source_boxes: Vec::new(),
            tile_entities: Vec::new(),
            entities: Vec::new(),
            block_ticks: Vec::new(),
            fluid_ticks: Vec::new(),
            version: lit.version,
            sub_version: lit.sub_version,
            data_version: lit.data_version,
            metadata: lit.metadata.clone(),
        };

        for region in &lit.regions {
            let lut: Vec<u32> = region
                .palette
                .iter()
                .map(|b| {
                    // Cave air and void air are air: never blocks to build.
                    if b.is_air() {
                        return 0;
                    }
                    *index_of.entry(b.clone()).or_insert_with(|| {
                        palette.push(b.clone());
                        (palette.len() - 1) as u32
                    })
                })
                .collect();
            let min = region.min_corner();
            let d = region.dims();
            if region.blocks.len() != d.x as usize * d.y as usize * d.z as usize {
                return Err(Error::Format(format!("region `{}`: block array does not match its size", region.name)));
            }
            let mut i = 0usize;
            for y in 0..d.y as i32 {
                for z in 0..d.z as i32 {
                    for x in 0..d.x as i32 {
                        let g = lut[region.blocks[i] as usize];
                        if g != 0 {
                            positions.push(min + IVec3::new(x, y, z));
                            states.push(g);
                        }
                        i += 1;
                    }
                }
            }
            s.source_boxes.push(region.bounds());
            for te in &region.tile_entities {
                s.tile_entities.push(Placed { pos: placed_pos(te, min)?, data: te.clone() });
            }
            for t in &region.block_ticks {
                s.block_ticks.push(Placed { pos: placed_pos(t, min)?, data: t.clone() });
            }
            for t in &region.fluid_ticks {
                s.fluid_ticks.push(Placed { pos: placed_pos(t, min)?, data: t.clone() });
            }
            for e in &region.entities {
                s.entities.push(Placed { pos: region.position.as_dvec3() + entity_pos(e)?, data: e.clone() });
            }
        }
        s.palette = palette;
        s.positions = positions;
        s.states = states;
        s.resolve_overlaps()?;
        Ok(s)
    }

    /// Litematica allows overlapping regions: identical duplicates are merged,
    /// different non-air blocks at one position are an error. Tile entities
    /// and scheduled ticks are kept once per position (the first one read).
    fn resolve_overlaps(&mut self) -> Result<()> {
        dedupe_by_pos(&mut self.tile_entities);
        dedupe_by_pos(&mut self.block_ticks);
        dedupe_by_pos(&mut self.fluid_ticks);
        if self.source_boxes.len() < 2 {
            return Ok(());
        }
        let mut order: Vec<u32> = (0..self.positions.len() as u32).collect();
        order.sort_unstable_by_key(|&i| pos_key(self.positions[i as usize]));
        let mut drop = vec![false; self.positions.len()];
        for w in order.windows(2) {
            let (a, b) = (w[0] as usize, w[1] as usize);
            if self.positions[a] == self.positions[b] {
                if self.states[a] != self.states[b] {
                    return Err(Error::Overlap(self.positions[a]));
                }
                drop[a.max(b)] = true;
            }
        }
        if drop.iter().any(|&d| d) {
            let mut k = 0;
            self.positions.retain(|_| (!drop[k], k += 1).0);
            k = 0;
            self.states.retain(|_| (!drop[k], k += 1).0);
        }
        Ok(())
    }

    /// Output regions matching the source regions (named `names[i]`, or
    /// "Region_<i>"), each holding the blocks, tile entities, ticks and
    /// entities inside it — for saving an edited structure in its original layout.
    /// A position covered by several boxes goes to the first one.
    pub fn source_output_regions(&self, names: &[String]) -> Vec<OutputRegion> {
        let mut out: Vec<OutputRegion> = self
            .source_boxes
            .iter()
            .enumerate()
            .map(|(i, b)| OutputRegion {
                name: names.get(i).cloned().unwrap_or_else(|| format!("Region_{}", i + 1)),
                bounds: *b,
                blocks: Vec::new(),
                tile_entities: Vec::new(),
                entities: Vec::new(),
                block_ticks: Vec::new(),
                fluid_ticks: Vec::new(),
            })
            .collect();
        if out.is_empty() {
            return out;
        }
        let find = |p: IVec3| self.source_boxes.iter().position(|b| b.contains(p));
        for (i, &p) in self.positions.iter().enumerate() {
            if let Some(r) = find(p) {
                out[r].blocks.push(i as u32);
            }
        }
        for (i, t) in self.tile_entities.iter().enumerate() {
            if let Some(r) = find(t.pos) {
                out[r].tile_entities.push(i);
            }
        }
        for (i, t) in self.block_ticks.iter().enumerate() {
            if let Some(r) = find(t.pos) {
                out[r].block_ticks.push(i);
            }
        }
        for (i, t) in self.fluid_ticks.iter().enumerate() {
            if let Some(r) = find(t.pos) {
                out[r].fluid_ticks.push(i);
            }
        }
        for (i, e) in self.entities.iter().enumerate() {
            out[find(e.pos.floor().as_ivec3()).unwrap_or(0)].entities.push(i);
        }
        out
    }

    /// Build a Litematica file from output regions (each must contain its blocks).
    pub fn to_litematic(&self, regions: &[OutputRegion], metadata: Metadata) -> Result<Litematic> {
        let mut out = Vec::with_capacity(regions.len());
        for r in regions {
            let min = r.bounds.min;
            let dims = r.bounds.size().as_uvec3();
            let mut region = Region::new(r.name.clone(), min, dims);
            let mut local: HashMap<u32, u32> = HashMap::new();
            for &bi in &r.blocks {
                let p = self.positions[bi as usize];
                if !r.bounds.contains(p) {
                    return Err(Error::Format(format!("block at {p} is outside region `{}`", r.name)));
                }
                let state = self.states[bi as usize];
                let li = *local.entry(state).or_insert_with(|| {
                    region.palette.push(self.palette[state as usize].clone());
                    (region.palette.len() - 1) as u32
                });
                let idx = region.index((p - min).as_uvec3());
                region.blocks[idx] = li;
            }
            for &i in &r.tile_entities {
                region.tile_entities.push(with_int_xyz(&self.tile_entities[i], min));
            }
            for &i in &r.block_ticks {
                region.block_ticks.push(with_int_xyz(&self.block_ticks[i], min));
            }
            for &i in &r.fluid_ticks {
                region.fluid_ticks.push(with_int_xyz(&self.fluid_ticks[i], min));
            }
            for &i in &r.entities {
                // Output regions have positive sizes, so Position == min corner.
                let e = &self.entities[i];
                let mut data = e.data.clone();
                let rel = e.pos - min.as_dvec3();
                data.insert(
                    "Pos".into(),
                    Tag::List(List { element_type: tag_id::DOUBLE, items: rel.to_array().map(Tag::Double).to_vec() }),
                );
                region.entities.push(data);
            }
            out.push(region);
        }
        Ok(Litematic {
            version: self.version,
            sub_version: self.sub_version,
            data_version: self.data_version,
            metadata,
            regions: out,
        })
    }
}

/// Block coordinates of a loaded schematic lie in `-COORD_LIMIT..COORD_LIMIT`
/// on every axis: [`pos_key`] (and its copies in the compare and split crates)
/// packs each coordinate into 21 bits. Reading a file outside that range fails.
pub const COORD_LIMIT: i32 = 1 << 20;

/// Sortable key for a block position. Only injective for coordinates in
/// `-COORD_LIMIT..COORD_LIMIT` (21 bits per axis), see [`COORD_LIMIT`].
pub(crate) fn pos_key(p: IVec3) -> u64 {
    let o = |v: i32| (v as i64 + (1 << 20)) as u64 & 0x1F_FFFF;
    (o(p.x) << 42) | (o(p.y) << 21) | o(p.z)
}

/// Keep the first item at each position.
fn dedupe_by_pos(items: &mut Vec<Placed<IVec3>>) {
    let mut seen = HashSet::with_capacity(items.len());
    items.retain(|t| seen.insert(t.pos));
}

/// Absolute position of a tile entity or tick whose `x`/`y`/`z` are relative
/// to `min`; it must stay within [`COORD_LIMIT`].
fn placed_pos(c: &Compound, min: IVec3) -> Result<IVec3> {
    let axis = |key: &str, origin: i32| -> Result<i32> {
        let v = c.int(key)?.checked_add(i64::from(origin));
        v.filter(|v| (-i64::from(COORD_LIMIT)..i64::from(COORD_LIMIT)).contains(v)).map(|v| v as i32).ok_or_else(|| {
            Error::Format(format!("tile entity or tick: {key} is beyond the supported coordinates (±{COORD_LIMIT})"))
        })
    };
    Ok(IVec3::new(axis("x", min.x)?, axis("y", min.y)?, axis("z", min.z)?))
}

fn with_int_xyz(p: &Placed<IVec3>, min: IVec3) -> Compound {
    let rel = p.pos - min;
    let mut data = p.data.clone();
    data.insert("x".into(), Tag::Int(rel.x));
    data.insert("y".into(), Tag::Int(rel.y));
    data.insert("z".into(), Tag::Int(rel.z));
    data
}

fn entity_pos(c: &Compound) -> Result<DVec3> {
    let l = c.list("Pos")?;
    let v: Vec<f64> = l.items.iter().filter_map(Tag::as_f64).collect();
    match v[..] {
        [x, y, z] => Ok(DVec3::new(x, y, z)),
        _ => Err(Error::Format("entity Pos must have 3 numbers".into())),
    }
}

#[cfg(test)]
#[path = "structure_tests.rs"]
mod tests;
