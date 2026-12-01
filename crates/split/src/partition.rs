//! Recursive guillotine partition (one run of the multi-start).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use litestudio_materials::MaterialTable;
use litestudio_schematic::{BlockBox, IVec3};

use crate::{Grid, PartitionParams, RegionShape, SECTOR_Y_PENALTY, SplitError};

const BIG: f64 = 1000.0;
const NONE: u32 = u32::MAX;

pub(crate) struct Leaf {
    pub bounds: BlockBox,
    pub idx: Vec<u32>,
    pub hist: Vec<u64>,
    pub slots: u64,
    pub content: Option<BlockBox>,
}

pub(crate) struct Run {
    pub leaves: Vec<Leaf>,
    pub quality: f64,
}

pub(crate) struct Ctx<'a> {
    /// Occupied cells of the whole schematic.
    pub grid: &'a Grid,
    pub positions: &'a [IVec3],
    pub states: &'a [u32],
    pub table: &'a MaterialTable,
    pub params: &'a PartitionParams,
    pub cancel: &'a AtomicBool,
    /// Blocks already placed in a final leaf, summed over all runs (progress).
    pub done_blocks: &'a AtomicU64,
}

/// Penalty for elongated footprints, discounted by future splits.
fn shape(d: [f64; 3], n: f64) -> f64 {
    let dx = d[0].max(1.0);
    let dz = d[2].max(1.0);
    let ratio = dx.max(dz) / dx.min(dz);
    (ratio / n).max(1.0).ln()
}

impl Ctx<'_> {
    pub fn run(&self, root: BlockBox, fill: f64) -> Result<Run, SplitError> {
        let mut leaves = self.partition(root, fill)?;
        if self.params.merge {
            leaves = self.merge(leaves);
        }
        let quality = self.quality(&leaves);
        Ok(Run { leaves, quality })
    }

    fn fits(&self, slots: u64, dims: IVec3) -> bool {
        if slots > u64::from(self.params.capacity) {
            return false;
        }
        let within = |d: i32, ms: u32| u32::try_from(d).is_ok_and(|d| d <= ms);
        self.params.max_span.is_none_or(|ms| within(dims.x, ms) && within(dims.z, ms))
    }

    fn leaf(&self, bounds: BlockBox, idx: Vec<u32>) -> Leaf {
        let mut hist = self.table.empty_histogram();
        self.table.accumulate(&mut hist, idx.iter().map(|&i| self.states[i as usize]));
        let slots = self.table.slots(&hist);
        let content = BlockBox::enclosing(idx.iter().map(|&i| self.positions[i as usize]));
        Leaf { bounds, idx, hist, slots, content }
    }

    /// Estimated number of regions for a part.
    fn estimate(&self, slots: u64, dims: [f64; 3], fill: f64) -> f64 {
        let cap = f64::from(self.params.capacity);
        let mut n = if slots <= u64::from(self.params.capacity) { 1.0 } else { (slots as f64 / (cap * fill)).ceil() };
        if let Some(ms) = self.params.max_span {
            let ms = f64::from(ms);
            n = n.max((dims[0] / ms).ceil() * (dims[2] / ms).ceil());
        }
        n.max(1.0)
    }

    fn partition(&self, root: BlockBox, fill: f64) -> Result<Vec<Leaf>, SplitError> {
        let mut leaves = Vec::new();
        let mut stack = vec![(root, (0..self.positions.len() as u32).collect::<Vec<u32>>())];
        while let Some((bounds, idx)) = stack.pop() {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(SplitError::Cancelled);
            }
            if idx.is_empty() {
                continue;
            }
            let leaf = self.leaf(bounds, idx);
            let dims = leaf.content.map_or(IVec3::ZERO, |c| c.size());
            let cut = if self.fits(leaf.slots, dims) { None } else { self.best_cut(&leaf, fill) };
            match cut {
                None if leaf.slots > u64::from(self.params.capacity) => {
                    // Only a single block cannot be cut further.
                    let at = leaf.content.map_or(bounds.min, |c| c.min);
                    return Err(SplitError::BlockOverCapacity {
                        at,
                        slots: leaf.slots,
                        capacity: self.params.capacity,
                    });
                }
                None => {
                    self.done_blocks.fetch_add(leaf.idx.len() as u64, Ordering::Relaxed);
                    leaves.push(leaf);
                }
                Some((axis, at)) => {
                    let (b1, b2) = bounds.split(axis, at);
                    let (left, right): (Vec<u32>, Vec<u32>) =
                        leaf.idx.iter().partition(|&&i| self.positions[i as usize][axis] < at);
                    stack.push((b2, right));
                    stack.push((b1, left));
                }
            }
        }
        Ok(leaves)
    }

    /// Best plane `(axis, coordinate)` to cut `leaf`, or None for a single block.
    fn best_cut(&self, leaf: &Leaf, fill: f64) -> Option<(usize, i32)> {
        let p = self.params;
        let cap = f64::from(p.capacity);
        let content = leaf.content?;
        let cmin = content.min;
        let ext = content.size();
        let rel: Vec<[u32; 3]> =
            leaf.idx.iter().map(|&i| (self.positions[i as usize] - cmin).as_uvec3().to_array()).collect();

        // Items present in this node, compacted.
        let mut remap = vec![NONE; self.table.n_items()];
        let mut stack_local = Vec::new();
        for (i, &q) in leaf.hist.iter().enumerate() {
            if q > 0 {
                remap[i] = stack_local.len() as u32;
                stack_local.push(u64::from(self.table.stack[i]));
            }
        }
        let m = stack_local.len().max(1);
        let mut units: Vec<(u32, u32, u64)> = Vec::with_capacity(leaf.idx.len());
        for (j, &i) in leaf.idx.iter().enumerate() {
            for (item, cnt) in self.table.items_of(self.states[i as usize]) {
                units.push((j as u32, remap[item as usize], u64::from(cnt)));
            }
        }
        let slots_of = |q: &[u64]| -> u64 { q.iter().zip(&stack_local).map(|(&q, &s)| q.div_ceil(s)).sum() };

        let mut best: Option<(f64, usize, i32)> = None;
        for a in 0..3 {
            let l = ext[a] as usize;
            if l < 2 {
                continue;
            }
            let cuts = l - 1;

            // Slot cost of both sides for every cut.
            let mut counts = vec![0u64; l * m];
            for &(j, it, c) in &units {
                counts[rel[j as usize][a] as usize * m + it as usize] += c;
            }
            let mut total = vec![0u64; m];
            for row in counts.chunks_exact(m) {
                for (t, &c) in total.iter_mut().zip(row) {
                    *t += c;
                }
            }
            let mut cum = vec![0u64; m];
            let mut suf = vec![0u64; m];
            let mut sp = vec![0u64; cuts];
            let mut sq = vec![0u64; cuts];
            for k in 0..cuts {
                for ((c, s), (&row, &t)) in
                    cum.iter_mut().zip(&mut suf).zip(counts[k * m..(k + 1) * m].iter().zip(&total))
                {
                    *c += row;
                    *s = t - *c;
                }
                sp[k] = slots_of(&cum);
                sq[k] = slots_of(&suf);
            }

            // Content extents of both parts along every axis, empty-layer gaps along Y.
            let mut slice_occ = vec![false; l];
            for r in &rel {
                slice_occ[r[a] as usize] = true;
            }
            let mut dims_p = vec![[0f64; 3]; cuts];
            let mut dims_q = vec![[0f64; 3]; cuts];
            let mut gap_p = vec![0f64; cuts];
            let mut gap_q = vec![0f64; cuts];
            {
                let mut last = -1i64;
                for k in 0..cuts {
                    if slice_occ[k] {
                        last = k as i64;
                    }
                    dims_p[k][a] = (last + 1) as f64;
                }
                let mut first = l as i64;
                for k in (1..l).rev() {
                    if slice_occ[k] {
                        first = k as i64;
                    }
                    dims_q[k - 1][a] = (l as i64 - first) as f64;
                }
            }
            if a == 1 {
                let mut occ_c = vec![0f64; l];
                let mut acc = 0.0;
                for k in 0..l {
                    acc += f64::from(u8::from(slice_occ[k]));
                    occ_c[k] = acc;
                }
                for k in 0..cuts {
                    gap_p[k] = (dims_p[k][1] - occ_c[k]) / dims_p[k][1];
                    gap_q[k] = (dims_q[k][1] - (occ_c[l - 1] - occ_c[k])) / dims_q[k][1];
                }
            }
            for b in (0..3).filter(|&b| b != a) {
                let lb = ext[b] as usize;
                let mut occ = vec![false; l * lb];
                for r in &rel {
                    occ[r[a] as usize * lb + r[b] as usize] = true;
                }
                // Prefix parts: rows 0..=k; suffix parts: rows k+1..l.
                let sweep = |rows: &mut dyn Iterator<Item = usize>,
                             dims: &mut [[f64; 3]],
                             gaps: &mut [f64],
                             out: &dyn Fn(usize) -> usize| {
                    let mut seen = vec![false; lb];
                    let (mut count, mut lo, mut hi) = (0usize, usize::MAX, 0usize);
                    for k in rows {
                        for (x, s) in occ[k * lb..(k + 1) * lb].iter().zip(seen.iter_mut().enumerate()) {
                            if *x && !*s.1 {
                                *s.1 = true;
                                count += 1;
                                lo = lo.min(s.0);
                                hi = hi.max(s.0);
                            }
                        }
                        let o = out(k);
                        if o < dims.len() {
                            let d = (hi + 1 - lo) as f64;
                            dims[o][b] = d;
                            if b == 1 {
                                gaps[o] += (d - count as f64) / d;
                            }
                        }
                    }
                };
                sweep(&mut (0..cuts), &mut dims_p, &mut gap_p, &|k| k);
                sweep(&mut (1..l).rev(), &mut dims_q, &mut gap_q, &|k| k - 1);
            }

            // Touching block pairs across every plane (both blocks in this node).
            let mut contact = vec![0u32; cuts];
            if p.w_contact > 0.0 {
                let mut step = IVec3::ZERO;
                step[a] = 1;
                for (j, &i) in leaf.idx.iter().enumerate() {
                    let k = rel[j][a] as usize;
                    let q = self.positions[i as usize] + step;
                    if k < cuts && leaf.bounds.contains(q) && self.grid.has(q) {
                        contact[k] += 1;
                    }
                }
            }
            let contact_scale = (leaf.idx.len() as f64).powf(2.0 / 3.0).max(1.0);

            let y_term = match (a, p.shape) {
                (1, RegionShape::Floors) => -p.y_bonus,
                (1, RegionShape::Sectors) => SECTOR_Y_PENALTY,
                _ => 0.0,
            };
            for k in 0..cuts {
                let np = self.estimate(sp[k], dims_p[k], fill);
                let nq = self.estimate(sq[k], dims_q[k], fill);
                let balance = (sp[k] as f64 / np - sq[k] as f64 / nq).abs() / cap;
                let score = BIG * (np + nq)
                    + p.w_balance * balance
                    + p.w_shape * (shape(dims_p[k], np) + shape(dims_q[k], nq))
                    + p.w_gap * (gap_p[k] + gap_q[k])
                    + p.w_contact * f64::from(contact[k]) / contact_scale
                    + y_term;
                if best.is_none_or(|(s, ..)| score < s) {
                    best = Some((score, a, cmin[a] + k as i32 + 1));
                }
            }
        }
        best.filter(|(s, ..)| s.is_finite()).map(|(_, a, at)| (a, at))
    }

    /// Merge neighbouring leaves that share a full face and fit together.
    fn merge(&self, mut leaves: Vec<Leaf>) -> Vec<Leaf> {
        type FaceKey = (usize, i32, [(i32, i32); 2]);
        loop {
            let mut keys: HashMap<FaceKey, usize> = HashMap::new();
            let mut faces: Vec<[Option<usize>; 2]> = Vec::new();
            for (i, lf) in leaves.iter().enumerate() {
                let (lo, hi) = (lf.bounds.min, lf.bounds.max);
                for a in 0..3 {
                    let mut o = [(0, 0); 2];
                    for (slot, b) in (0..3).filter(|&b| b != a).enumerate() {
                        o[slot] = (lo[b], hi[b]);
                    }
                    for (side, at) in [(0, hi[a]), (1, lo[a])] {
                        let n = faces.len();
                        let f = *keys.entry((a, at, o)).or_insert(n);
                        if f == n {
                            faces.push([None, None]);
                        }
                        faces[f][side] = Some(i);
                    }
                }
            }
            let mut cands = Vec::new();
            for f in &faces {
                let [Some(i), Some(j)] = *f else { continue };
                let hist: Vec<u64> = leaves[i].hist.iter().zip(&leaves[j].hist).map(|(a, b)| a + b).collect();
                let slots = self.table.slots(&hist);
                let content = match (leaves[i].content, leaves[j].content) {
                    (Some(a), Some(b)) => Some(a.union(&b)),
                    (a, b) => a.or(b),
                };
                if self.fits(slots, content.map_or(IVec3::ZERO, |c| c.size())) {
                    cands.push((slots, i, j, hist, content));
                }
            }
            if cands.is_empty() {
                return leaves;
            }
            cands.sort_by_key(|c| c.0); // stable, like Python's sort
            let mut used = vec![false; leaves.len()];
            let mut merged = Vec::new();
            for (slots, i, j, hist, content) in cands {
                if used[i] || used[j] {
                    continue;
                }
                used[i] = true;
                used[j] = true;
                let mut idx = std::mem::take(&mut leaves[i].idx);
                idx.extend_from_slice(&leaves[j].idx);
                merged.push(Leaf { bounds: leaves[i].bounds.union(&leaves[j].bounds), idx, hist, slots, content });
            }
            leaves = leaves.into_iter().zip(used).filter(|(_, u)| !u).map(|(l, _)| l).chain(merged).collect();
        }
    }

    /// Lower is better: elongated footprints and uneven loads.
    fn quality(&self, leaves: &[Leaf]) -> f64 {
        if leaves.is_empty() {
            return 0.0;
        }
        let shape_sum: f64 = leaves
            .iter()
            .map(|l| {
                let s = l.content.map_or(IVec3::ONE, |c| c.size()).as_dvec3();
                shape([s.x, s.y, s.z], 1.0)
            })
            .sum();
        let cap = f64::from(self.params.capacity);
        let loads: Vec<f64> = leaves.iter().map(|l| l.slots as f64 / cap).collect();
        let n = loads.len() as f64;
        let mean = loads.iter().sum::<f64>() / n;
        let std = (loads.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n).sqrt();
        shape_sum + self.params.w_balance * std * n
    }
}
