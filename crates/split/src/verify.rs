//! Exactness check: `Union(Region_001..Region_N) == original`.

use litestudio_materials::{BlockItemResolver, MaterialTable};
use litestudio_schematic::nbt::Compound;
use litestudio_schematic::{BlockBox, BlockState, IVec3, Placed, Structure};

#[derive(Debug, Clone, Default)]
pub struct VerifyReport {
    pub ok: bool,
    pub errors: Vec<String>,
    pub blocks: usize,
    pub regions: usize,
    pub covered_volume: u64,
    pub tile_entities: usize,
    pub entities: usize,
}

/// Sortable key of a block position. Only injective for coordinates in
/// `-COORD_LIMIT..COORD_LIMIT` (21 bits per axis), which
/// [`litestudio_schematic::COORD_LIMIT`] guarantees for loaded schematics.
fn pos_key(p: IVec3) -> u64 {
    let o = |v: i32| (i64::from(v) + (1 << 20)) as u64 & 0x1F_FFFF;
    (o(p.x) << 42) | (o(p.y) << 21) | o(p.z)
}

fn canonical(s: &Structure) -> Vec<(u64, &BlockState)> {
    let mut v: Vec<_> =
        s.positions.iter().zip(&s.states).map(|(&p, &st)| (pos_key(p), &s.palette[st as usize])).collect();
    v.sort_unstable_by_key(|r| r.0);
    v
}

fn stripped(data: &Compound, drop: &[&str]) -> String {
    let mut c = data.clone();
    for k in drop {
        c.shift_remove(*k);
    }
    format!("{c:?}")
}

fn multiset_int(items: &[Placed<IVec3>]) -> Vec<(u64, String)> {
    let mut v: Vec<_> = items.iter().map(|t| (pos_key(t.pos), stripped(&t.data, &["x", "y", "z"]))).collect();
    v.sort();
    v
}

/// `split` is the split schematic read back (its `source_boxes` are the
/// output regions). Checks: (1) regions are disjoint, (2) identical blocks,
/// positions and states, (3) every original position (air included) is
/// covered, (4) tile entities / ticks / entities preserved, (5) capacity.
pub fn verify(
    original: &Structure,
    split: &Structure,
    capacity: Option<u32>,
    resolver: &BlockItemResolver,
) -> VerifyReport {
    let mut errors = Vec::new();
    let boxes: &[BlockBox] = &split.source_boxes;

    // 1. disjoint
    let mut overlap = false;
    'outer: for (i, a) in boxes.iter().enumerate() {
        for (j, b) in boxes.iter().enumerate().skip(i + 1) {
            if a.intersects(b) {
                errors.push(format!("regions {} and {} overlap", i + 1, j + 1));
                overlap = true;
                break 'outer;
            }
        }
    }

    // 2. same blocks
    let (ca, cb) = (canonical(original), canonical(split));
    if ca.len() != cb.len() {
        errors.push(format!("block count differs: original {}, split {}", ca.len(), cb.len()));
    } else if ca.iter().zip(&cb).any(|(a, b)| a.0 != b.0) {
        errors.push("block positions differ".into());
    } else {
        let n = ca.iter().zip(&cb).filter(|(a, b)| a.1 != b.1).count();
        if n > 0 {
            errors.push(format!("{n} block states differ"));
        }
    }

    // 3. coverage (boxes are disjoint, so summing intersections is exact)
    let covered_volume = boxes.iter().map(BlockBox::volume).sum();
    if !overlap {
        for sb in &original.source_boxes {
            let cov: u64 = boxes.iter().filter_map(|b| b.intersection(sb)).map(|b| b.volume()).sum();
            if cov != sb.volume() {
                errors.push(format!("{} original positions (air) not covered by any region", sb.volume() - cov));
            }
        }
    }

    // 4. extras
    for (label, a, b) in [
        ("tile entities", &original.tile_entities, &split.tile_entities),
        ("block ticks", &original.block_ticks, &split.block_ticks),
        ("fluid ticks", &original.fluid_ticks, &split.fluid_ticks),
    ] {
        let (ma, mb) = (multiset_int(a), multiset_int(b));
        if ma != mb {
            errors.push(format!("{label} differ ({} vs {})", ma.len(), mb.len()));
        }
    }
    let ents = |s: &Structure| {
        let mut v: Vec<_> = s
            .entities
            .iter()
            .map(|e| ((e.pos * 1e6).round().as_i64vec3().to_array(), stripped(&e.data, &["Pos"])))
            .collect();
        v.sort();
        v
    };
    let (ea, eb) = (ents(original), ents(split));
    if ea != eb {
        errors.push(format!("entities differ ({} vs {})", ea.len(), eb.len()));
    }

    // 5. capacity
    if let Some(cap) = capacity {
        let table = MaterialTable::build(&split.palette, resolver);
        let mut hists = vec![table.empty_histogram(); boxes.len()];
        // Blocks of one region are contiguous in a structure read from a file,
        // so remembering the last hit keeps this close to O(N).
        let mut last = 0usize;
        for (&p, &s) in split.positions.iter().zip(&split.states) {
            if !boxes.get(last).is_some_and(|b| b.contains(p)) {
                match boxes.iter().position(|b| b.contains(p)) {
                    Some(r) => last = r,
                    None => continue,
                }
            }
            table.accumulate(&mut hists[last], [s]);
        }
        for (i, h) in hists.iter().enumerate() {
            let slots = table.slots(h);
            if slots > u64::from(cap) {
                errors.push(format!("region {} needs {slots} slots > {cap}", i + 1));
            }
        }
    }

    VerifyReport {
        ok: errors.is_empty(),
        errors,
        blocks: ca.len(),
        regions: boxes.len(),
        covered_volume,
        tile_entities: split.tile_entities.len(),
        entities: split.entities.len(),
    }
}
