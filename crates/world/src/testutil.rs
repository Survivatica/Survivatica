//! Writing synthetic worlds, for tests only (feature `test-util`): the
//! reader itself never writes anything.

use std::path::Path;

use glam::IVec3;
use litestudio_nbt::{Compound, Compression, List, Tag, to_bytes};
use litestudio_schematic::BlockState;

/// Pack 4096 indices of `bits` bits, never spanning two longs (1.16+).
pub fn pack(indices: &[u16], bits: u32) -> Vec<i64> {
    let per_long = (64 / bits) as usize;
    indices
        .chunks(per_long)
        .map(|c| c.iter().enumerate().fold(0u64, |acc, (k, &v)| acc | u64::from(v) << (k as u32 * bits)) as i64)
        .collect()
}

/// Chunk NBT payload compressed with `scheme` (1 gzip, 2 zlib, 3 none).
pub fn encode(nbt: &Compound, scheme: u8) -> Vec<u8> {
    let compression = match scheme {
        1 => Compression::Gzip,
        2 => Compression::Zlib,
        _ => Compression::None,
    };
    to_bytes("", nbt, compression).expect("valid NBT")
}

/// A chunk to write: (cx, cz, payload, compression, timestamp).
pub type RawChunk = (i32, i32, Vec<u8>, u8, u32);

/// Write `r.<rx>.<rz>.mca` in `dir` holding `chunks`.
pub fn write_region(dir: &Path, rx: i32, rz: i32, chunks: &[RawChunk]) {
    let mut header = vec![0u8; 8192];
    let mut body: Vec<u8> = Vec::new();
    for (cx, cz, payload, scheme, timestamp) in chunks {
        let sector = 2 + body.len() / 4096;
        let mut data = ((payload.len() + 1) as u32).to_be_bytes().to_vec();
        data.push(*scheme);
        data.extend_from_slice(payload);
        let sectors = data.len().div_ceil(4096);
        data.resize(sectors * 4096, 0);
        body.extend_from_slice(&data);
        let i = ((cx & 31) + (cz & 31) * 32) as usize * 4;
        header[i..i + 3].copy_from_slice(&(sector as u32).to_be_bytes()[1..]);
        header[i + 3] = sectors as u8;
        header[4096 + i..4096 + i + 4].copy_from_slice(&timestamp.to_be_bytes());
    }
    header.extend_from_slice(&body);
    std::fs::write(dir.join(format!("r.{rx}.{rz}.mca")), header).expect("writing a test region");
}

/// A 1.18+ chunk holding `blocks` (world positions inside the chunk).
pub fn chunk(cx: i32, cz: i32, blocks: &[(IVec3, BlockState)]) -> Compound {
    let mut sections: std::collections::BTreeMap<i32, (Vec<BlockState>, Vec<u16>)> = Default::default();
    for (p, s) in blocks {
        let (palette, ix) =
            sections.entry(p.y.div_euclid(16)).or_insert_with(|| (vec![BlockState::air()], vec![0; 4096]));
        let k = palette.iter().position(|q| q == s).unwrap_or_else(|| {
            palette.push(s.clone());
            palette.len() - 1
        });
        let (x, y, z) = (p.x.rem_euclid(16), p.y.rem_euclid(16), p.z.rem_euclid(16));
        ix[(y * 256 + z * 16 + x) as usize] = k as u16;
    }
    let list: Vec<Compound> = sections
        .into_iter()
        .map(|(y, (palette, ix))| {
            let bits = (usize::BITS - (palette.len() - 1).leading_zeros()).max(4);
            let mut bs = Compound::new();
            let items = palette.iter().map(|s| Tag::Compound(s.to_nbt())).collect();
            bs.insert("palette".into(), Tag::List(List { element_type: litestudio_nbt::tag_id::COMPOUND, items }));
            bs.insert("data".into(), Tag::LongArray(pack(&ix, bits)));
            let mut s = Compound::new();
            s.insert("Y".into(), Tag::Byte(y as i8));
            s.insert("block_states".into(), Tag::Compound(bs));
            s
        })
        .collect();
    let mut root = Compound::new();
    root.insert("DataVersion".into(), Tag::Int(4671));
    root.insert("xPos".into(), Tag::Int(cx));
    root.insert("zPos".into(), Tag::Int(cz));
    root.insert("sections".into(), Tag::List(List::of_compounds(list)));
    root
}

/// Write a world (level.dat + overworld regions) holding `blocks`.
pub fn write_world(root: &Path, blocks: &[(IVec3, BlockState)], timestamp: u32) {
    let region = root.join("region");
    std::fs::create_dir_all(&region).expect("test world folder");
    let mut data = Compound::new();
    data.insert("LevelName".into(), Tag::String("Test world".into()));
    let mut level = Compound::new();
    level.insert("Data".into(), Tag::Compound(data));
    litestudio_nbt::write_file(root.join("level.dat"), &level, Compression::Gzip).expect("level.dat");
    let mut by_chunk: std::collections::BTreeMap<(i32, i32), Vec<(IVec3, BlockState)>> = Default::default();
    for (p, s) in blocks {
        by_chunk.entry((p.x.div_euclid(16), p.z.div_euclid(16))).or_default().push((*p, s.clone()));
    }
    let mut by_region: std::collections::BTreeMap<(i32, i32), Vec<RawChunk>> = Default::default();
    for ((cx, cz), b) in by_chunk {
        by_region.entry((cx >> 5, cz >> 5)).or_default().push((cx, cz, encode(&chunk(cx, cz, &b), 2), 2, timestamp));
    }
    for ((rx, rz), chunks) in by_region {
        write_region(&region, rx, rz, &chunks);
    }
}
