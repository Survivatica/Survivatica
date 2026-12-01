//! Block-by-block comparison of a base schematic with an aligned progress capture.

use glam::IVec3;
use litestudio_schematic::{BlockBox, BlockState, Structure};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::filter::{AIR, Interner, PropertyFilter, is_air_like};
use crate::transform::Transform;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CompareOptions {
    pub ignore: PropertyFilter,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CompareStats {
    pub base_blocks: usize,
    pub built: usize,
    pub remaining: usize,
    pub wrong: usize,
    pub extra: usize,
    /// Remaining blocks outside the (transformed) progress capture: maybe built,
    /// just not captured.
    pub outside_capture: usize,
    /// `built / base_blocks` in percent.
    pub completion: f32,
}

#[derive(Debug, Clone, Default)]
pub struct Comparison {
    pub transform: Transform,
    /// Base block indices correctly present in the progress capture.
    pub built: Vec<u32>,
    /// Base block indices with nothing (air) in the progress capture.
    pub remaining: Vec<u32>,
    /// Base block indices where the capture has a different, non-air block.
    pub wrong: Vec<u32>,
    /// Capture blocks inside the base's bounds where the base has air (base coordinates).
    pub extra: Vec<(IVec3, BlockState)>,
    pub outside_capture: usize,
    pub stats: CompareStats,
}

/// Sortable/hashable key of a block position. Only injective for coordinates
/// in `-COORD_LIMIT..COORD_LIMIT` (21 bits per axis), which
/// [`litestudio_schematic::COORD_LIMIT`] guarantees for loaded schematics.
#[inline]
pub(crate) fn pos_key(p: IVec3) -> u64 {
    let o = |v: i32| (v as i64 + (1 << 20)) as u64 & 0x1F_FFFF;
    (o(p.x) << 42) | (o(p.y) << 21) | o(p.z)
}

/// Position → block index lookup over a structure.
pub(crate) fn position_index(s: &Structure) -> FxHashMap<u64, u32> {
    let mut map = FxHashMap::with_capacity_and_hasher(s.positions.len(), Default::default());
    for (i, &p) in s.positions.iter().enumerate() {
        map.insert(pos_key(p), i as u32);
    }
    map
}

/// Canonical ids of the base palette and of the transformed progress palette.
pub(crate) fn canonical_palettes(
    base: &Structure,
    progress: &Structure,
    transform: &Transform,
    filter: PropertyFilter,
    interner: &mut Interner,
) -> (Vec<u32>, Vec<u32>) {
    let b = canonical_base(base, filter, interner);
    (b, canonical_progress(progress, transform, filter, interner))
}

/// Canonical ids of the base palette.
pub(crate) fn canonical_base(base: &Structure, filter: PropertyFilter, interner: &mut Interner) -> Vec<u32> {
    base.palette.iter().map(|s| interner.id(s, filter)).collect()
}

/// Canonical ids of the progress palette once transformed.
pub(crate) fn canonical_progress(
    progress: &Structure,
    transform: &Transform,
    filter: PropertyFilter,
    interner: &mut Interner,
) -> Vec<u32> {
    progress.palette.iter().map(|s| interner.id(&transform.apply_state(s), filter)).collect()
}

fn inside_any(boxes: &[BlockBox], p: IVec3) -> bool {
    boxes.iter().any(|b| b.contains(p))
}

/// Compare `base` with `progress` placed by `transform` (progress → base).
pub fn compare(base: &Structure, progress: &Structure, transform: &Transform, options: &CompareOptions) -> Comparison {
    let mut interner = Interner::default();
    let (base_canon, prog_canon) = canonical_palettes(base, progress, transform, options.ignore, &mut interner);
    let index = position_index(base);
    let base_boxes = &base.source_boxes;

    // 0 = not seen, 1 = built, 2 = wrong.
    let mut status = vec![0u8; base.block_count()];
    let mut extra = Vec::new();
    for (&p, &s) in progress.positions.iter().zip(&progress.states) {
        let canon = prog_canon[s as usize];
        if canon == AIR {
            continue;
        }
        let q = transform.apply_pos(p);
        match index.get(&pos_key(q)) {
            Some(&bi) if base_canon[base.states[bi as usize] as usize] != AIR => {
                let bc = base_canon[base.states[bi as usize] as usize];
                status[bi as usize] = if bc == canon { 1 } else { 2 };
            }
            // Base has nothing (or cave air...) here.
            _ if inside_any(base_boxes, q) => {
                extra.push((q, transform.apply_state(&progress.palette[s as usize])));
            }
            _ => {}
        }
    }

    let capture: Vec<BlockBox> = progress.source_boxes.iter().map(|b| transform.apply_box(b)).collect();
    let (mut built, mut remaining, mut wrong) = (Vec::new(), Vec::new(), Vec::new());
    let mut outside_capture = 0;
    for (i, st) in status.iter().enumerate() {
        match st {
            1 => built.push(i as u32),
            2 => wrong.push(i as u32),
            _ => {
                // Air-like base blocks (cave air...) are nothing to build.
                if is_air_like(&base.palette[base.states[i] as usize]) {
                    continue;
                }
                if !inside_any(&capture, base.positions[i]) {
                    outside_capture += 1;
                }
                remaining.push(i as u32);
            }
        }
    }
    let base_blocks = built.len() + remaining.len() + wrong.len();
    let stats = CompareStats {
        base_blocks,
        built: built.len(),
        remaining: remaining.len(),
        wrong: wrong.len(),
        extra: extra.len(),
        outside_capture,
        completion: if base_blocks == 0 { 100.0 } else { built.len() as f32 * 100.0 / base_blocks as f32 },
    };
    Comparison { transform: *transform, built, remaining, wrong, extra, outside_capture, stats }
}

/// The part of `base` still to build: remaining blocks, plus wrong ones if
/// `include_wrong` (they have to be broken and replaced).
///
/// Tile entities and scheduled ticks are kept only for kept positions.
/// Entities (item frames, armor stands, paintings) are not compared, so they
/// are all kept: placing them again is harmless and easy to skip.
pub fn remaining_structure(base: &Structure, cmp: &Comparison, include_wrong: bool) -> Structure {
    let mut keep: Vec<u32> = cmp.remaining.clone();
    if include_wrong {
        keep.extend_from_slice(&cmp.wrong);
    }
    keep.sort_unstable();

    // Compact palette, air stays at 0.
    let mut remap = vec![u32::MAX; base.palette.len()];
    remap[0] = 0;
    let mut palette = vec![base.palette[0].clone()];
    let mut positions = Vec::with_capacity(keep.len());
    let mut states = Vec::with_capacity(keep.len());
    for &i in &keep {
        let s = base.states[i as usize] as usize;
        if remap[s] == u32::MAX {
            remap[s] = palette.len() as u32;
            palette.push(base.palette[s].clone());
        }
        positions.push(base.positions[i as usize]);
        states.push(remap[s]);
    }
    let kept: FxHashSet<u64> = positions.iter().map(|&p| pos_key(p)).collect();
    let filter_placed = |v: &[litestudio_schematic::Placed<IVec3>]| -> Vec<_> {
        v.iter().filter(|t| kept.contains(&pos_key(t.pos))).cloned().collect()
    };
    let mut metadata = base.metadata.clone();
    metadata.name =
        format!("{} (reste à construire)", if metadata.name.is_empty() { "Schematic" } else { &metadata.name });
    Structure {
        palette,
        positions,
        states,
        source_boxes: base.source_boxes.clone(),
        tile_entities: filter_placed(&base.tile_entities),
        entities: base.entities.clone(),
        block_ticks: filter_placed(&base.block_ticks),
        fluid_ticks: filter_placed(&base.fluid_ticks),
        version: base.version,
        sub_version: base.sub_version,
        data_version: base.data_version,
        metadata,
    }
}
