//! Block data of a chunk, from 1.13 to 26.x:
//!
//! * 1.18+ (root-level `sections`, each with `block_states {palette, data}`);
//! * 1.13–1.17 (`Level.Sections`, each with `Palette` and `BlockStates`;
//!   before 1.16 the indices may span two longs);
//! * 26.3+ palette entries use `id`/`properties` instead of
//!   `Name`/`Properties`, and may be a plain string (default state).
//!
//! Old chunks keep their format until the game saves them again, so every
//! chunk is decoded according to its own layout.

use litestudio_nbt::{Compound, CompoundExt, Tag};
use litestudio_schematic::BlockState;

use crate::{Error, Result};

/// First data version (20w17a, 1.16) whose packed indices never span two longs.
const NO_SPANNING: i64 = 2529;
const SECTION_BLOCKS: usize = 4096;

/// A 16×16×16 section: its palette and, unless it holds a single state, the
/// palette index of each block in YZX order (`y * 256 + z * 16 + x`).
#[derive(Debug, Clone)]
pub struct Section {
    pub y: i32,
    pub palette: Vec<BlockState>,
    pub indices: Option<Vec<u16>>,
}

impl Section {
    pub fn state_at(&self, i: usize) -> &BlockState {
        match &self.indices {
            Some(ix) => &self.palette[ix[i] as usize],
            None => &self.palette[0],
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChunkData {
    pub x: i32,
    pub z: i32,
    pub data_version: i32,
    pub sections: Vec<Section>,
}

fn int(c: &Compound, key: &str) -> Option<i64> {
    c.get(key).and_then(Tag::as_i64)
}

/// Bits per packed index for a palette of `len` entries.
fn bits_for(len: usize) -> u32 {
    let needed = if len <= 1 { 0 } else { usize::BITS - (len - 1).leading_zeros() };
    needed.max(4)
}

/// A palette entry: `{Name, Properties}`, `{id, properties}` or a bare id.
fn parse_state(tag: &Tag) -> Result<BlockState> {
    match tag {
        Tag::String(id) => Ok(BlockState::simple(id)),
        Tag::Compound(c) => {
            let id = c
                .get("Name")
                .or_else(|| c.get("id"))
                .and_then(Tag::as_str)
                .ok_or_else(|| Error::Format("palette entry without a block id".into()))?;
            let props = match c.get("Properties").or_else(|| c.get("properties")) {
                Some(Tag::Compound(p)) => p.iter().filter_map(|(k, v)| Some((k.as_str(), v.as_str()?))).collect(),
                _ => Vec::new(),
            };
            Ok(BlockState::new(id, props))
        }
        _ => Err(Error::Format("unexpected palette entry".into())),
    }
}

/// Unpack 4096 indices of `bits` bits each.
fn unpack(data: &[i64], bits: u32, spanning: bool, palette_len: usize) -> Result<Vec<u16>> {
    let mask = (1u64 << bits) - 1;
    let mut out = Vec::with_capacity(SECTION_BLOCKS);
    if spanning {
        if data.len() * 64 < SECTION_BLOCKS * bits as usize {
            return Err(Error::Torn("block data too short".into()));
        }
        for i in 0..SECTION_BLOCKS {
            let bit = i * bits as usize;
            let (word, shift) = (bit / 64, (bit % 64) as u32);
            let mut v = (data[word] as u64) >> shift;
            if shift + bits > 64 {
                v |= (data[word + 1] as u64) << (64 - shift);
            }
            out.push((v & mask) as u16);
        }
    } else {
        let per_long = (64 / bits) as usize;
        if data.len() < SECTION_BLOCKS.div_ceil(per_long) {
            return Err(Error::Torn("block data too short".into()));
        }
        'outer: for &word in data {
            let mut w = word as u64;
            for _ in 0..per_long {
                out.push((w & mask) as u16);
                if out.len() == SECTION_BLOCKS {
                    break 'outer;
                }
                w >>= bits;
            }
        }
    }
    if out.iter().any(|&i| i as usize >= palette_len) {
        return Err(Error::Torn("block index outside the palette".into()));
    }
    Ok(out)
}

fn parse_section(s: &Compound, data_version: i64) -> Result<Option<Section>> {
    let Some(y) = int(s, "Y") else { return Ok(None) };
    // 1.18+: block_states {palette, data}; before: Palette + BlockStates.
    let (palette, data, spanning) = if let Some(Tag::Compound(bs)) = s.get("block_states") {
        let Some(Tag::List(p)) = bs.get("palette") else { return Ok(None) };
        let data = match bs.get("data") {
            Some(Tag::LongArray(d)) => Some(d.as_slice()),
            _ => None,
        };
        (p, data, false)
    } else if let Some(Tag::List(p)) = s.get("Palette") {
        let data = match s.get("BlockStates") {
            Some(Tag::LongArray(d)) => Some(d.as_slice()),
            _ => None,
        };
        (p, data, data_version < NO_SPANNING)
    } else {
        return Ok(None);
    };
    let palette: Vec<BlockState> = palette.items.iter().map(parse_state).collect::<Result<_>>()?;
    if palette.is_empty() {
        return Ok(None);
    }
    if palette.len() > usize::from(u16::MAX) {
        return Err(Error::Format("section palette too large".into()));
    }
    let indices = match data {
        Some(d) if palette.len() > 1 => Some(unpack(d, bits_for(palette.len()), spanning, palette.len())?),
        None if palette.len() > 1 => return Err(Error::Torn("block data missing".into())),
        _ => None,
    };
    Ok(Some(Section { y: y as i8 as i32, palette, indices }))
}

/// Decode the blocks of a chunk's NBT root.
pub fn parse_chunk(root: &Compound) -> Result<ChunkData> {
    let data_version = int(root, "DataVersion").unwrap_or(0);
    let level = match root.get("Level") {
        Some(Tag::Compound(l)) => l,
        _ => root,
    };
    let x = level.int("xPos").map_err(|_| Error::Torn("chunk without position".into()))?;
    let z = level.int("zPos").map_err(|_| Error::Torn("chunk without position".into()))?;
    let mut sections = Vec::new();
    if let Some(Tag::List(list)) = level.get("sections").or_else(|| level.get("Sections")) {
        for s in list.compounds() {
            if let Some(section) = parse_section(s, data_version)? {
                sections.push(section);
            }
        }
    }
    Ok(ChunkData { x: x as i32, z: z as i32, data_version: data_version as i32, sections })
}

#[cfg(test)]
pub(crate) fn pack_spanning(indices: &[u16], bits: u32) -> Vec<i64> {
    let mut out = vec![0u64; (indices.len() * bits as usize).div_ceil(64)];
    for (i, &v) in indices.iter().enumerate() {
        let bit = i * bits as usize;
        let (word, shift) = (bit / 64, (bit % 64) as u32);
        out[word] |= u64::from(v) << shift;
        if shift + bits > 64 {
            out[word + 1] |= u64::from(v) >> (64 - shift);
        }
    }
    out.into_iter().map(|v| v as i64).collect()
}
