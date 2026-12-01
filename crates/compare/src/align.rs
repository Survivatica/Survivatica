//! Automatic alignment of a progress capture onto the base schematic.
//!
//! For each of the 8 orientations (4 rotations × optional mirror):
//! 1. **Hough voting**: pairs of identical *rare* block states (one in each
//!    file) vote for the translation that would superimpose them. Rare states
//!    (chests, signs, coloured blocks...) give few, informative pairs; common
//!    ones (stone, dirt) are skipped. Votes are capped per orientation, so the
//!    cost does not grow with the size of the files.
//! 2. The best translations of every orientation are ranked by counting
//!    matching blocks on a sample of the capture.
//! 3. The best ones are refined by hill climbing over neighbouring offsets
//!    (uniform builds with no rare block can make votes tie between offsets
//!    one block apart), then re-counted exactly.
//!
//! Total cost: O(N) to index the base + O(budget) votes + O(sample) checks.

use std::sync::atomic::{AtomicBool, Ordering};

use glam::IVec3;
use litestudio_schematic::Structure;
use rayon::prelude::*;
use rustc_hash::FxHashMap;

use crate::compare::{CompareOptions, canonical_base, canonical_progress, pos_key, position_index};
use crate::filter::{AIR, Interner};
use crate::transform::Transform;

/// Maximum number of (base, capture) pairs voting per orientation.
const VOTE_BUDGET: u64 = 1_000_000;
/// Translations kept per orientation after voting.
const OFFSETS_PER_ORIENTATION: usize = 6;
/// Capture blocks used to rank candidates before the exact count.
const RANKING_SAMPLE: usize = 60_000;
/// Candidates refined by local search.
const REFINED_CANDIDATES: usize = 10;
/// Candidates returned.
const MAX_CANDIDATES: usize = 5;
/// Offsets tried around a candidate during refinement.
const NEIGHBOURS: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlignmentCandidate {
    pub transform: Transform,
    /// Capture blocks that land on the same (canonical) block in the base.
    pub matches: usize,
    /// Non-air blocks in the capture.
    pub progress_blocks: usize,
    /// `matches / min(base blocks, capture blocks)`, in 0..=1.
    pub score: f32,
}

struct Orientation {
    transform: Transform,
    /// Canonical id of each capture palette entry once oriented.
    canon: Vec<u32>,
}

/// Best alignments of `progress` onto `base`, best first (empty if nothing
/// matches or if `cancel` is set).
pub fn find_alignment(
    base: &Structure,
    progress: &Structure,
    options: &CompareOptions,
    cancel: &AtomicBool,
) -> Vec<AlignmentCandidate> {
    if base.block_count() == 0 || progress.block_count() == 0 {
        return Vec::new();
    }
    let mut interner = Interner::default();
    // The base palette does not depend on the orientation: canonicalise it once.
    let base_canon = canonical_base(base, options.ignore, &mut interner);
    let orientations: Vec<Orientation> = Transform::orientations()
        .map(|(rotation, mirror)| {
            let transform = Transform::new(rotation, mirror, IVec3::ZERO);
            Orientation { transform, canon: canonical_progress(progress, &transform, options.ignore, &mut interner) }
        })
        .collect();
    let n_canon = interner.len();

    // Base blocks grouped by canonical id; capture blocks grouped by palette entry.
    let mut base_by_canon: Vec<Vec<u32>> = vec![Vec::new(); n_canon];
    for (i, &s) in base.states.iter().enumerate() {
        let c = base_canon[s as usize];
        if c != AIR {
            base_by_canon[c as usize].push(i as u32);
        }
    }
    let mut prog_by_state: Vec<Vec<u32>> = vec![Vec::new(); progress.palette.len()];
    for (i, &s) in progress.states.iter().enumerate() {
        prog_by_state[s as usize].push(i as u32);
    }
    let index = position_index(base);
    if cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }

    // 1. Voting, one orientation per task.
    let candidates: Vec<Transform> = orientations
        .par_iter()
        .flat_map_iter(|o| {
            vote(o, base, progress, &base_by_canon, &prog_by_state, n_canon, cancel)
                .into_iter()
                .map(move |offset| Transform { offset, ..o.transform })
        })
        .collect();
    if cancel.load(Ordering::Relaxed) || candidates.is_empty() {
        return Vec::new();
    }

    // 2. Rank on a sample, then count exactly for the best few.
    let canon_of = |t: &Transform| &orientations.iter().find(|o| o.transform.same_orientation(t)).expect("known").canon;
    let count = |t: &Transform, stride: usize| -> usize {
        let canon = canon_of(t);
        progress
            .positions
            .iter()
            .zip(&progress.states)
            .step_by(stride)
            .filter(|&(&p, &s)| {
                let c = canon[s as usize];
                c != AIR
                    && index
                        .get(&pos_key(t.apply_pos(p)))
                        .is_some_and(|&bi| base_canon[base.states[bi as usize] as usize] == c)
            })
            .count()
    };
    let stride = (progress.block_count() / RANKING_SAMPLE).max(1);
    let mut ranked: Vec<(usize, Transform)> = candidates.par_iter().map(|t| (count(t, stride), *t)).collect();
    ranked.sort_by_key(|(m, _)| std::cmp::Reverse(*m));
    ranked.truncate(REFINED_CANDIDATES);

    // 3. Local refinement: when no state is rare (very uniform builds), votes
    // can tie between neighbouring offsets; climb to the best nearby offset.
    let mut ranked: Vec<(usize, Transform)> = ranked
        .into_par_iter()
        .map(|(mut best, mut t)| {
            loop {
                let step = NEIGHBOURS
                    .iter()
                    .map(|d| Transform { offset: t.offset + *d, ..t })
                    .map(|c| (count(&c, stride), c))
                    .max_by_key(|(m, _)| *m)
                    .expect("non-empty");
                if step.0 <= best || cancel.load(Ordering::Relaxed) {
                    return (best, t);
                }
                (best, t) = step;
            }
        })
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.offset.to_array().cmp(&b.1.offset.to_array())));
    dedupe_transforms(&mut ranked);
    ranked.truncate(MAX_CANDIDATES);
    if cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }

    let progress_blocks =
        progress.states.iter().filter(|&&s| !crate::filter::is_air_like(&progress.palette[s as usize])).count();
    let denom = progress_blocks.min(base.block_count()).max(1) as f32;
    let mut out: Vec<AlignmentCandidate> = ranked
        .par_iter()
        .map(|(_, t)| {
            let matches = count(t, 1);
            AlignmentCandidate { transform: *t, matches, progress_blocks, score: matches as f32 / denom }
        })
        .collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.matches));
    out
}

/// Keep the first occurrence of every transform, wherever the duplicates are
/// (refinement can bring several candidates to the same transform, and other
/// orientations with the same count and offset can sort between them).
fn dedupe_transforms(ranked: &mut Vec<(usize, Transform)>) {
    let mut seen: Vec<Transform> = Vec::with_capacity(ranked.len());
    ranked.retain(|&(_, t)| {
        let new = !seen.contains(&t);
        if new {
            seen.push(t);
        }
        new
    });
}

/// Hough voting for one orientation: the most voted translations.
fn vote(
    o: &Orientation,
    base: &Structure,
    progress: &Structure,
    base_by_canon: &[Vec<u32>],
    prog_by_state: &[Vec<u32>],
    n_canon: usize,
    cancel: &AtomicBool,
) -> Vec<IVec3> {
    // Capture palette entries per canonical id, and counts.
    let mut prog_states_by_canon: Vec<Vec<u32>> = vec![Vec::new(); n_canon];
    let mut prog_count = vec![0u64; n_canon];
    for (s, &c) in o.canon.iter().enumerate() {
        if c != AIR && !prog_by_state[s].is_empty() {
            prog_states_by_canon[c as usize].push(s as u32);
            prog_count[c as usize] += prog_by_state[s].len() as u64;
        }
    }
    // Rarest shared states first.
    let mut shared: Vec<(u64, u32)> = (0..n_canon as u32)
        .filter(|&c| prog_count[c as usize] > 0 && !base_by_canon[c as usize].is_empty())
        .map(|c| (prog_count[c as usize] * base_by_canon[c as usize].len() as u64, c))
        .collect();
    shared.sort_unstable();

    let mut votes: FxHashMap<IVec3, u32> = FxHashMap::default();
    let mut budget = VOTE_BUDGET;
    for (pairs, c) in shared {
        if budget == 0 || cancel.load(Ordering::Relaxed) {
            break;
        }
        let bases = &base_by_canon[c as usize];
        // Subsample the capture side when this state alone exceeds the budget.
        let stride = pairs.div_ceil(budget).max(1) as usize;
        let mut used = 0u64;
        let mut k = 0usize;
        for &s in &prog_states_by_canon[c as usize] {
            for &pi in &prog_by_state[s as usize] {
                k += 1;
                if !(k - 1).is_multiple_of(stride) {
                    continue;
                }
                let op = o.transform.orient_pos(progress.positions[pi as usize]);
                for &bi in bases {
                    *votes.entry(base.positions[bi as usize] - op).or_insert(0) += 1;
                }
                used += bases.len() as u64;
            }
        }
        budget = budget.saturating_sub(used);
    }
    let mut best: Vec<(u32, IVec3)> = votes.into_iter().map(|(off, n)| (n, off)).collect();
    // Partial sort: we only need the top few.
    let k = OFFSETS_PER_ORIENTATION.min(best.len());
    if k == 0 {
        return Vec::new();
    }
    best.select_nth_unstable_by(k - 1, |a, b| b.0.cmp(&a.0).then_with(|| a.1.to_array().cmp(&b.1.to_array())));
    best.truncate(k);
    best.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_array().cmp(&b.1.to_array())));
    best.into_iter().map(|(_, off)| off).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transform::{Mirror, Rotation};

    #[test]
    fn dedupe_removes_non_consecutive_duplicates() {
        let a = Transform::new(Rotation::R0, Mirror::None, IVec3::X);
        let b = Transform::new(Rotation::R180, Mirror::None, IVec3::X);
        let mut ranked = vec![(5, a), (5, b), (5, a), (4, b)];
        dedupe_transforms(&mut ranked);
        assert_eq!(ranked, vec![(5, a), (5, b)]);
    }
}
