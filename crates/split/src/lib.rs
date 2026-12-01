//! Split a schematic into build regions that each fit in N shulker boxes.
//!
//! Algorithm (first written as a Python prototype, now removed):
//!
//! 1. **Guillotine partition into disjoint boxes.** The bounding box is cut
//!    recursively by axis-aligned planes, so every region is a box, regions
//!    never overlap and together they tile the bounding box: exact
//!    reconstruction holds by construction.
//! 2. **Choosing a cut.** For a box over capacity, every plane along X, Y and Z
//!    is evaluated at once from per-slice material histograms (running sums give
//!    the exact, non-additive slot cost of both sides of every cut), scored by
//!
//!    ```text
//!    score = 1000 * (n_left + n_right)              estimated regions
//!          + w_balance * |load_left - load_right|   even load per region
//!          + w_shape   * (shape_left + shape_right) no thin strips
//!          + w_gap     * (gap_left + gap_right)     no empty Y layers inside
//!          + w_contact * contacts / blocks^(2/3)    cut through streets, not buildings
//!          ± horizontal term                        sectors (default) or floors
//!    ```
//!
//!    **Sectors** (default) penalise horizontal cuts: a region is a piece of
//!    the map from the ground up, so everything in it can be reached on foot
//!    while building. **Floors** prefer horizontal cuts (the original
//!    behaviour): regions are layers that can span the whole map.
//! 3. **Merge pass**: neighbours sharing a full face that still fit are merged.
//! 4. **Multi-start** over several `fill` targets (in parallel); fewest regions
//!    wins, then best shape quality.
//! 5. **Build order**: never build a region before one below it with an
//!    overlapping footprint; otherwise go to the nearest buildable region.
//! 6. **Floating islands**: groups of blocks of a region touching neither the
//!    ground (the layer of the lowest block) nor a region built before (they
//!    need scaffolding) are reported per region.
//!
//! Cost: O(N log R) for N blocks and R regions, plus O(R²) for merge/order.
//! Memory also grows with the volume of the bounding box (dense occupancy
//! grids), which is capped by [`MAX_SPLIT_VOLUME`].

mod order;
mod output;
mod partition;
mod report;
mod verify;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use litestudio_materials::{BlockItemResolver, MaterialLine, MaterialTable, SHULKER_CAPACITY_SLOTS};
use litestudio_schematic::{BlockBox, IVec3, Structure};
use rayon::prelude::*;

pub use order::build_order;
pub use output::{to_litematic, to_output_regions};
pub use report::{RegionBill, region_bills, whole_bill};
pub use verify::{VerifyReport, verify};

/// Overall shape of the regions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RegionShape {
    /// Pieces of the map from the ground up: walkable while building.
    #[default]
    Sectors,
    /// Horizontal layers, possibly spanning the whole map.
    Floors,
}

/// Largest bounding box (in cells, air included) [`split`] accepts: its
/// occupancy grids take about 6 bytes per cell.
pub const MAX_SPLIT_VOLUME: u64 = 1 << 30;

/// Penalty of a horizontal cut with [`RegionShape::Sectors`] (larger than
/// every quality term, smaller than one region).
const SECTOR_Y_PENALTY: f64 = 3.0;

/// Tuning of the partitioner.
#[derive(Debug, Clone, PartialEq)]
pub struct PartitionParams {
    /// Slots available per build step (64 shulkers × 27 = 1728).
    pub capacity: u32,
    /// Fill targets tried by the multi-start (estimated capacity per region).
    pub fill_targets: Vec<f32>,
    pub w_balance: f64,
    pub w_shape: f64,
    pub w_gap: f64,
    /// Preference for horizontal cuts with [`RegionShape::Floors`].
    pub y_bonus: f64,
    /// Cost of cutting through touching blocks.
    pub w_contact: f64,
    pub shape: RegionShape,
    /// Optional cap on a region's X and Z extent (blocks).
    pub max_span: Option<u32>,
    /// Merge neighbouring regions that fit together.
    pub merge: bool,
}

impl Default for PartitionParams {
    fn default() -> Self {
        Self {
            capacity: SHULKER_CAPACITY_SLOTS,
            fill_targets: vec![0.98, 0.95, 0.92, 0.88],
            w_balance: 1.0,
            w_shape: 1.0,
            w_gap: 2.0,
            y_bonus: 0.15,
            w_contact: 1.0,
            shape: RegionShape::Sectors,
            max_span: None,
            merge: true,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SplitError {
    #[error("cancelled")]
    Cancelled,
    #[error("the schematic contains no blocks")]
    Empty,
    #[error("capacity must be at least 2 slots (got {0}): a single block can need 2 slots")]
    CapacityTooSmall(u32),
    #[error("at least one fill target is required")]
    NoFillTarget,
    #[error("fill targets must be greater than 0 and at most 1 (got {0})")]
    InvalidFillTarget(f32),
    #[error("the maximum span must be at least 1 block")]
    InvalidMaxSpan,
    #[error("the schematic spans {}x{}x{} blocks, too large to split (at most {MAX_SPLIT_VOLUME} cells)", .0.x, .0.y, .0.z)]
    TooLarge(IVec3),
    #[error("a single block at {at} needs {slots} slots, more than the capacity of {capacity}")]
    BlockOverCapacity { at: IVec3, slots: u64, capacity: u32 },
    #[error(transparent)]
    Schematic(#[from] litestudio_schematic::Error),
}

/// One build step.
#[derive(Debug, Clone)]
pub struct SplitRegion {
    /// `Region_001`, `Region_002`, ... in build order.
    pub name: String,
    /// Region box (air included); boxes tile the schematic's bounding box.
    pub bounds: BlockBox,
    /// Bounds of the blocks actually present.
    pub content: Option<BlockBox>,
    /// Bounds of each floating island: blocks touching neither the ground
    /// (the lowest block's layer) nor a region built before (scaffolding needed).
    pub islands: Vec<BlockBox>,
    /// Indices into `Structure::positions/states`, sorted.
    pub blocks: Vec<u32>,
    pub slots: u32,
    pub materials: Vec<MaterialLine>,
}

#[derive(Debug, Clone)]
pub struct SplitResult {
    /// Regions in build order.
    pub regions: Vec<SplitRegion>,
    pub capacity: u32,
    /// Slots if everything were built at once.
    pub total_slots_merged: u64,
    /// No partition can use fewer regions than this.
    pub lower_bound: usize,
    /// Fill target of the retained run.
    pub fill_target: f32,
    /// Every run of the multi-start: (fill target, regions, quality — lower is better).
    pub tried: Vec<(f32, usize, f64)>,
}

impl SplitResult {
    pub fn total_slots(&self) -> u64 {
        self.regions.iter().map(|r| u64::from(r.slots)).sum()
    }
}

/// `0.95f32` widened as the decimal the user typed (0.95), not 0.949999988…
fn f32_to_f64_decimal(v: f32) -> f64 {
    v.to_string().parse().unwrap_or(f64::from(v))
}

/// `Region_001` … with at least 3 digits.
pub fn region_names(n: usize) -> Vec<String> {
    let width = n.to_string().len().max(3);
    (1..=n).map(|i| format!("Region_{i:0width$}")).collect()
}

/// Split `structure` into regions of at most `params.capacity` slots.
///
/// `progress` is called from the calling thread with values in `[0, 1]`;
/// setting `cancel` aborts with [`SplitError::Cancelled`].
pub fn split(
    structure: &Structure,
    params: &PartitionParams,
    resolver: &BlockItemResolver,
    progress: &dyn Fn(f32),
    cancel: &AtomicBool,
) -> Result<SplitResult, SplitError> {
    validate(params)?;
    let root = match (structure.block_count(), structure.bounds()) {
        (0, _) | (_, None) => return Err(SplitError::Empty),
        (_, Some(b)) => b,
    };
    if root.volume() > MAX_SPLIT_VOLUME {
        return Err(SplitError::TooLarge(root.size()));
    }
    let table = MaterialTable::build(&structure.palette, resolver);
    let done = AtomicU64::new(0);
    let grid = Grid::new(root, &structure.positions);
    let ctx = partition::Ctx {
        grid: &grid,
        positions: &structure.positions,
        states: &structure.states,
        table: &table,
        params,
        cancel,
        done_blocks: &done,
    };

    progress(0.0);
    let runs = std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            params.fill_targets.par_iter().map(|&fill| ctx.run(root, f32_to_f64_decimal(fill))).collect::<Vec<_>>()
        });
        let total = (structure.block_count() * params.fill_targets.len()) as f64;
        while !worker.is_finished() {
            progress((done.load(Ordering::Relaxed) as f64 / total * 0.95) as f32);
            std::thread::sleep(Duration::from_millis(15));
        }
        worker.join().expect("partition worker panicked")
    });

    let mut tried = Vec::with_capacity(runs.len());
    let mut best: Option<(usize, partition::Run)> = None;
    for (run, &fill) in runs.into_iter().zip(&params.fill_targets) {
        let run = run?;
        tried.push((fill, run.leaves.len(), run.quality));
        let better = best.as_ref().is_none_or(|(_, b)| (run.leaves.len(), run.quality) < (b.leaves.len(), b.quality));
        if better {
            best = Some((tried.len() - 1, run));
        }
    }
    let (best_i, run) = best.expect("at least one fill target");

    let boxes: Vec<BlockBox> = run.leaves.iter().map(|l| l.bounds).collect();
    let order = build_order(&boxes);
    let mut leaves: Vec<Option<partition::Leaf>> = run.leaves.into_iter().map(Some).collect();
    let names = region_names(order.len());
    let mut regions: Vec<SplitRegion> = order
        .into_iter()
        .zip(names)
        .map(|(k, name)| {
            let mut leaf = leaves[k].take().expect("each leaf ordered once");
            leaf.idx.sort_unstable();
            SplitRegion {
                name,
                bounds: leaf.bounds,
                content: leaf.content,
                islands: Vec::new(),
                blocks: leaf.idx,
                slots: leaf.slots as u32,
                materials: table.bill(&leaf.hist),
            }
        })
        .collect();

    let ground = structure.content_bounds().map_or(root.min.y, |c| c.min.y);
    let islands = floating_islands(structure, &regions_blocks(&regions), &grid, ground);
    for (region, islands) in regions.iter_mut().zip(islands) {
        region.islands = islands;
    }

    let total_slots_merged = table.slots(&table.histogram(structure.states.iter().copied()));
    progress(1.0);
    Ok(SplitResult {
        regions,
        capacity: params.capacity,
        total_slots_merged,
        lower_bound: total_slots_merged.div_ceil(u64::from(params.capacity)).max(1) as usize,
        fill_target: params.fill_targets[best_i],
        tried,
    })
}

/// Reject parameters the partitioner cannot work with.
fn validate(params: &PartitionParams) -> Result<(), SplitError> {
    if params.capacity < 2 {
        return Err(SplitError::CapacityTooSmall(params.capacity));
    }
    if params.fill_targets.is_empty() {
        return Err(SplitError::NoFillTarget);
    }
    // Written so that NaN is rejected too.
    if let Some(&bad) = params.fill_targets.iter().find(|&&f| !(f > 0.0 && f <= 1.0)) {
        return Err(SplitError::InvalidFillTarget(bad));
    }
    if params.max_span == Some(0) {
        return Err(SplitError::InvalidMaxSpan);
    }
    Ok(())
}

fn regions_blocks(regions: &[SplitRegion]) -> Vec<&[u32]> {
    regions.iter().map(|r| r.blocks.as_slice()).collect()
}

/// Which cells of a box hold a block.
pub(crate) struct Grid {
    pub bounds: BlockBox,
    cells: Vec<bool>,
}

impl Grid {
    fn new(bounds: BlockBox, positions: &[IVec3]) -> Self {
        let mut g = Self { bounds, cells: vec![false; bounds.volume() as usize] };
        for &p in positions {
            let i = g.index(p);
            g.cells[i] = true;
        }
        g
    }

    pub fn index(&self, p: IVec3) -> usize {
        let l = p - self.bounds.min;
        let d = self.bounds.size();
        (l.y as usize * d.z as usize + l.z as usize) * d.x as usize + l.x as usize
    }

    pub fn has(&self, p: IVec3) -> bool {
        self.bounds.contains(p) && self.cells[self.index(p)]
    }
}

/// Floating islands of every region (in build order): bounds of the groups
/// of blocks (26 neighbours) touching neither the ground (layer `ground`, the
/// lowest block's) nor a block of an earlier region.
fn floating_islands(structure: &Structure, regions: &[&[u32]], grid: &Grid, ground: i32) -> Vec<Vec<BlockBox>> {
    let b = grid.bounds;
    // Build step + 1 of every cell holding a block.
    let mut step = vec![0u32; grid.cells.len()];
    for (k, blocks) in regions.iter().enumerate() {
        for &i in blocks.iter() {
            step[grid.index(structure.positions[i as usize])] = k as u32 + 1;
        }
    }
    let mut seen = vec![false; step.len()];
    let mut out = Vec::with_capacity(regions.len());
    let mut stack = Vec::new();
    for (k, blocks) in regions.iter().enumerate() {
        let me = k as u32 + 1;
        let mut islands = Vec::new();
        for &bi in blocks.iter() {
            let start = structure.positions[bi as usize];
            if seen[grid.index(start)] {
                continue;
            }
            seen[grid.index(start)] = true;
            stack.push(start);
            let (mut grounded, mut lo, mut hi) = (false, start, start);
            while let Some(p) = stack.pop() {
                grounded |= p.y == ground;
                lo = lo.min(p);
                hi = hi.max(p);
                for d in NEIGHBOURS_26 {
                    let q = p + d;
                    if !b.contains(q) {
                        continue;
                    }
                    let qi = grid.index(q);
                    let s = step[qi];
                    if s != 0 && s < me {
                        grounded = true;
                    } else if s == me && !seen[qi] {
                        seen[qi] = true;
                        stack.push(q);
                    }
                }
            }
            if !grounded {
                islands.push(BlockBox::new(lo, hi + IVec3::ONE));
            }
        }
        out.push(islands);
    }
    out
}

const NEIGHBOURS_26: [IVec3; 26] = {
    let mut out = [IVec3::ZERO; 26];
    let mut n = 0;
    let mut i = 0;
    while i < 27 {
        let d = IVec3::new(i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1);
        if i != 13 {
            out[n] = d;
            n += 1;
        }
        i += 1;
    }
    out
};

#[cfg(test)]
mod tests;
