//! End-to-end tests: synthetic captures with known transforms.

use std::sync::atomic::AtomicBool;

use glam::IVec3;
use litestudio_schematic::{BlockBox, BlockState, Litematic, Structure};

use super::*;

/// Small deterministic PRNG (xorshift64*).
pub(crate) struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    pub fn chance(&mut self, p: f64) -> bool {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64 <= p
    }
}

/// Build a structure from (position, state) pairs.
pub(crate) fn structure(blocks: impl IntoIterator<Item = (IVec3, BlockState)>) -> Structure {
    let mut palette = vec![BlockState::air()];
    let mut ids = std::collections::HashMap::new();
    let (mut positions, mut states) = (Vec::new(), Vec::new());
    for (p, s) in blocks {
        let next = palette.len() as u32;
        let id = *ids.entry(s.clone()).or_insert_with(|| {
            palette.push(s);
            next
        });
        positions.push(p);
        states.push(id);
    }
    let bounds = BlockBox::enclosing(positions.iter().copied()).unwrap_or(BlockBox::new(IVec3::ZERO, IVec3::ONE));
    Structure {
        palette,
        positions,
        states,
        source_boxes: vec![bounds],
        tile_entities: vec![],
        entities: vec![],
        block_ticks: vec![],
        fluid_ticks: vec![],
        version: 7,
        sub_version: Some(1),
        data_version: 4671,
        metadata: Default::default(),
    }
}

fn blocks_of(s: &Structure) -> impl Iterator<Item = (IVec3, BlockState)> + '_ {
    s.positions.iter().zip(&s.states).map(|(&p, &st)| (p, s.palette[st as usize].clone()))
}

/// A varied base: walls of several materials, directional blocks, rare blocks.
fn synthetic_base(seed: u64) -> Structure {
    let mut rng = Rng::new(seed);
    let facings = ["north", "east", "south", "west"];
    let mut blocks = Vec::new();
    for x in 0..30 {
        for y in 0..14 {
            for z in 0..22 {
                if !rng.chance(0.45) {
                    continue;
                }
                let s = match rng.below(12) {
                    0..=3 => BlockState::simple("stone_bricks"),
                    4 => BlockState::new(
                        "oak_stairs",
                        [("facing", facings[rng.below(4) as usize]), ("half", "bottom"), ("shape", "straight")],
                    ),
                    5 => BlockState::new("oak_log", [("axis", ["x", "y", "z"][rng.below(3) as usize])]),
                    6 => BlockState::new("oak_sign", [("rotation", (rng.below(16)).to_string().as_str())]),
                    7 => BlockState::new("chest", [("facing", facings[rng.below(4) as usize]), ("type", "single")]),
                    8 => {
                        BlockState::simple(["red_wool", "blue_wool", "lime_wool", "gold_block"][rng.below(4) as usize])
                    }
                    9 => BlockState::new(
                        "rail",
                        [(
                            "shape",
                            ["north_south", "east_west", "north_east", "ascending_west"][rng.below(4) as usize],
                        )],
                    ),
                    _ => BlockState::simple("oak_planks"),
                };
                blocks.push((IVec3::new(x, y, z), s));
            }
        }
    }
    structure(blocks)
}

/// A survival capture of `base` placed with `truth` (capture → base): keeps
/// `keep` of the blocks, replaces a few with wrong ones, adds terrain.
fn synthetic_progress(
    base: &Structure,
    truth: &Transform,
    keep: f64,
    wrong: usize,
    seed: u64,
) -> (Structure, usize, usize) {
    let mut rng = Rng::new(seed);
    let inv = truth.inverse();
    let mut blocks = Vec::new();
    let (mut kept, mut wrong_made) = (0, 0);
    for (p, s) in blocks_of(base) {
        if !rng.chance(keep) {
            continue;
        }
        let s = if wrong_made < wrong && rng.chance(0.01) {
            wrong_made += 1;
            BlockState::simple("diamond_block")
        } else {
            kept += 1;
            s
        };
        blocks.push((inv.apply_pos(p), inv.apply_state(&s)));
    }
    // Terrain under the build (outside the base bounds).
    let bb = base.bounds().unwrap();
    for x in bb.min.x - 4..bb.max.x + 4 {
        for z in bb.min.z - 4..bb.max.z + 4 {
            blocks.push((inv.apply_pos(IVec3::new(x, bb.min.y - 1, z)), BlockState::simple("dirt")));
        }
    }
    (structure(blocks), kept, wrong_made)
}

#[test]
fn compare_counts_on_a_tiny_case() {
    let base = structure([
        (IVec3::new(0, 0, 0), BlockState::simple("stone")),
        (IVec3::new(1, 0, 0), BlockState::simple("stone")),
        (IVec3::new(2, 0, 0), BlockState::new("oak_leaves", [("distance", "1"), ("persistent", "true")])),
        (IVec3::new(3, 0, 0), BlockState::simple("dirt")),
    ]);
    let progress = structure([
        (IVec3::new(0, 0, 0), BlockState::simple("stone")),
        (IVec3::new(1, 0, 0), BlockState::simple("cobblestone")),
        (IVec3::new(2, 0, 0), BlockState::new("oak_leaves", [("distance", "7"), ("persistent", "false")])),
        (IVec3::new(0, 1, 0), BlockState::simple("torch")),
    ]);
    // Make the base bounds include y = 1 so the torch counts as extra.
    let mut base = base;
    base.source_boxes = vec![BlockBox::new(IVec3::ZERO, IVec3::new(4, 2, 1))];
    let c = compare(&base, &progress, &Transform::IDENTITY, &CompareOptions::default());
    assert_eq!((c.built.len(), c.wrong.len(), c.remaining.len(), c.extra.len()), (2, 1, 1, 1));
    assert_eq!(c.stats.completion, 50.0);
    let exact = compare(&base, &progress, &Transform::IDENTITY, &CompareOptions { ignore: PropertyFilter::Exact });
    assert_eq!(exact.wrong.len(), 2, "leaf distance counts in exact mode");

    let rest = remaining_structure(&base, &c, true);
    assert_eq!(rest.block_count(), 2);
    assert!(rest.metadata.name.ends_with("(reste à construire)"));
}

#[test]
fn alignment_recovers_every_orientation() {
    let base = synthetic_base(7);
    let mut rng = Rng::new(99);
    for (i, (rotation, mirror)) in Transform::orientations().enumerate() {
        let offset = IVec3::new(rng.below(200) as i32 - 100, rng.below(20) as i32 - 10, rng.below(200) as i32 - 100);
        let truth = Transform::new(rotation, mirror, offset);
        let (progress, kept, wrong) = synthetic_progress(&base, &truth, 0.7, 8, 1000 + i as u64);
        let found = find_alignment(&base, &progress, &CompareOptions::default(), &AtomicBool::new(false));
        assert!(!found.is_empty());
        assert_eq!(found[0].transform, truth, "orientation {i}: {:?}", &found[..found.len().min(3)]);
        let c = compare(&base, &progress, &found[0].transform, &CompareOptions::default());
        assert_eq!(c.built.len(), kept);
        assert_eq!(c.wrong.len(), wrong);
        assert_eq!(c.built.len() + c.wrong.len() + c.remaining.len(), base.block_count());
        assert_eq!(c.extra.len(), 0, "terrain is outside the base bounds");
    }
}

#[test]
fn identity_capture_is_fully_built() {
    let base = synthetic_base(3);
    let found = find_alignment(&base, &base, &CompareOptions::default(), &AtomicBool::new(false));
    assert_eq!(found[0].transform, Transform::IDENTITY);
    assert_eq!(found[0].matches, base.block_count());
    let c = compare(&base, &base, &Transform::IDENTITY, &CompareOptions::default());
    assert_eq!(c.stats.completion, 100.0);
    assert_eq!(remaining_structure(&base, &c, true).block_count(), 0);
}

#[test]
fn cancel_returns_nothing() {
    let base = synthetic_base(5);
    assert!(find_alignment(&base, &base, &CompareOptions::default(), &AtomicBool::new(true)).is_empty());
}

#[test]
fn pyramid_sample_with_rotation_mirror_and_offset() {
    let path =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../shématics/Temple Piramyde Final.litematic");
    if !path.exists() {
        eprintln!("sample missing, skipping");
        return;
    }
    let base = Structure::from_litematic(&Litematic::read(&path).unwrap()).unwrap();
    let truth = Transform::new(Rotation::R90, Mirror::X, IVec3::new(13, -2, 7));
    let (progress, kept, wrong) = synthetic_progress(&base, &truth, 0.6, 0, 42);
    let opts = CompareOptions::default();
    let found = find_alignment(&base, &progress, &opts, &AtomicBool::new(false));
    let best = found[0].transform;
    assert_eq!(best, truth, "{found:?}");
    let c = compare(&base, &progress, &best, &opts);
    // Volatile properties (leaf distance, fence connections...) never make a kept block wrong.
    assert_eq!(c.built.len(), kept);
    assert_eq!(c.wrong.len(), wrong);
    assert_eq!(c.remaining.len(), base.block_count() - kept);
    assert_eq!(c.extra.len(), 0);
    let rest = remaining_structure(&base, &c, false);
    assert_eq!(rest.block_count(), c.remaining.len());
}

#[test]
fn uniform_build_without_rare_blocks() {
    // Hollow boxes of only three states: every state is common, so votes tie
    // between neighbouring offsets and refinement must find the right one.
    let mut blocks = Vec::new();
    for bx in 0..4 {
        for bz in 0..4 {
            let (x0, z0) = (bx * 14, bz * 14);
            let h = 6 + (bx * 3 + bz * 5) % 9;
            for x in x0..x0 + 10 {
                for z in z0..z0 + 10 {
                    for y in 0..h {
                        let edge = x == x0 || x == x0 + 9 || z == z0 || z == z0 + 9;
                        let floor = y % 5 == 0;
                        if edge || floor {
                            let s = if floor {
                                "smooth_stone"
                            } else if (x + y + z) % 7 == 0 {
                                "glass"
                            } else {
                                "white_concrete"
                            };
                            blocks.push((IVec3::new(x, y, z), BlockState::simple(s)));
                        }
                    }
                }
            }
        }
    }
    let base = structure(blocks);
    let truth = Transform::new(Rotation::R270, Mirror::X, IVec3::new(-31, 4, 58));
    let (progress, kept, _) = synthetic_progress(&base, &truth, 0.6, 0, 11);
    let found = find_alignment(&base, &progress, &CompareOptions::default(), &AtomicBool::new(false));
    // This build is symmetric, so an equivalent transform may come first:
    // what matters is that it explains the capture as well as the truth.
    let best = compare(&base, &progress, &found[0].transform, &CompareOptions::default());
    let expected = compare(&base, &progress, &truth, &CompareOptions::default());
    assert_eq!(expected.built.len(), kept);
    assert_eq!(best.built.len(), expected.built.len(), "{:?}", &found[..found.len().min(3)]);
}
