use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use litestudio_materials::{BlockItemResolver, MaterialTable};
use litestudio_nbt::{Compound, Tag};
use litestudio_schematic::{BlockState, IVec3, Litematic, Metadata, Region, Structure, UVec3};

use super::*;

/// Tiny deterministic PRNG (xorshift) so tests need no extra dependency.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, p: f64) -> bool {
        (self.next() % 1_000_000) as f64 / 1e6 < p
    }
}

fn materials() -> Vec<BlockState> {
    let b = |id: &str, p: &[(&str, &str)]| BlockState::new(id, p.iter().copied());
    vec![
        b("stone", &[]),
        b("oak_planks", &[]),
        b("oak_slab", &[("type", "double")]),
        b("oak_slab", &[("type", "bottom")]),
        b("white_wool", &[]),
        b("glass", &[]),
        b("oak_sign", &[("rotation", "0")]),
        b("white_bed", &[("part", "foot")]),
        b("white_bed", &[("part", "head")]),
        b("candle", &[("candles", "3")]),
        b("wall_torch", &[("facing", "north")]),
        b("potted_poppy", &[]),
        b("nether_portal", &[("axis", "x")]),
    ]
}

/// Two regions (the second with negative sizes), layered random materials and
/// one chest with a tile entity per region.
fn synthetic(seed: u64) -> Litematic {
    let mut rng = Rng(seed.max(1));
    let mats = materials();
    let specs = [(IVec3::new(0, 0, 0), IVec3::new(20, 12, 16)), (IVec3::new(40, -3, 4), IVec3::new(-9, 7, -10))];
    let regions = specs
        .iter()
        .enumerate()
        .map(|(n, &(position, size))| {
            let mut r = Region::new(format!("R{n}"), IVec3::ZERO, size.abs().as_uvec3());
            r.position = position;
            r.size = size;
            r.palette.extend(mats.iter().cloned());
            r.palette.push(BlockState::new("chest", [("facing", "north")]));
            let d = r.dims();
            for y in 0..d.y {
                for z in 0..d.z {
                    for x in 0..d.x {
                        if rng.chance(0.6) {
                            let m = if rng.chance(0.8) {
                                ((y / 3) as u64 + rng.below(3)) % mats.len() as u64
                            } else {
                                rng.below(mats.len() as u64)
                            };
                            let i = r.index(UVec3::new(x, y, z));
                            r.blocks[i] = m as u32 + 1;
                        }
                    }
                }
            }
            r.blocks[0] = r.palette.len() as u32 - 1;
            let mut te = Compound::new();
            te.insert("id".into(), Tag::String("minecraft:chest".into()));
            for k in ["x", "y", "z"] {
                te.insert(k.into(), Tag::Int(0));
            }
            r.tile_entities.push(te);
            r
        })
        .collect();
    Litematic { version: 7, sub_version: Some(1), data_version: 4189, metadata: Metadata::default(), regions }
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("litestudio-split-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

fn run(s: &Structure, params: &PartitionParams) -> SplitResult {
    split(s, params, &BlockItemResolver::default(), &|_| {}, &AtomicBool::new(false)).unwrap()
}

/// Split, write, read back, verify; returns the result.
fn check(s: &Structure, capacity: u32, file: &str) -> SplitResult {
    let params = PartitionParams { capacity, ..Default::default() };
    let r = run(s, &params);
    let path = tmp(file);
    to_litematic(s, &r).unwrap().write(&path).unwrap();
    let back = Structure::from_litematic(&Litematic::read(&path).unwrap()).unwrap();
    let report = verify(s, &back, Some(capacity), &BlockItemResolver::default());
    assert!(report.ok, "{:?}", report.errors);
    assert!(r.regions.iter().all(|reg| reg.slots <= capacity));
    assert!(r.regions.len() >= r.lower_bound);
    assert_eq!(r.regions.iter().map(|x| x.blocks.len()).sum::<usize>(), s.block_count());
    r
}

#[test]
fn split_synthetic_is_exact_at_several_capacities() {
    let s = Structure::from_litematic(&synthetic(7)).unwrap();
    for cap in [1728, 60, 25, 8] {
        let r = check(&s, cap, &format!("syn_{cap}.litematic"));
        let table = MaterialTable::build(&s.palette, &BlockItemResolver::default());
        assert!(r.total_slots() >= table.slots(&table.histogram(s.states.iter().copied())));
    }
}

#[test]
fn regions_are_disjoint_and_named_in_order() {
    let s = Structure::from_litematic(&synthetic(3)).unwrap();
    let r = run(&s, &PartitionParams { capacity: 12, ..Default::default() });
    for (i, a) in r.regions.iter().enumerate() {
        assert_eq!(a.name, format!("Region_{:03}", i + 1));
        for b in &r.regions[i + 1..] {
            assert!(!a.bounds.intersects(&b.bounds));
        }
    }
}

#[test]
fn build_order_never_builds_above_before_below() {
    let s = Structure::from_litematic(&synthetic(5)).unwrap();
    let r = run(&s, &PartitionParams { capacity: 15, ..Default::default() });
    for (i, a) in r.regions.iter().enumerate() {
        for b in &r.regions[i + 1..] {
            let overlap_xz =
                (0..3).step_by(2).all(|k| a.bounds.min[k] < b.bounds.max[k] && b.bounds.min[k] < a.bounds.max[k]);
            assert!(!(overlap_xz && b.bounds.max.y <= a.bounds.min.y), "{} built before {}", a.name, b.name);
        }
    }
}

#[test]
fn tile_entities_follow_their_block() {
    let s = Structure::from_litematic(&synthetic(9)).unwrap();
    let r = run(&s, &PartitionParams { capacity: 10, ..Default::default() });
    let out = to_output_regions(&s, &r);
    for reg in &out {
        for &i in &reg.tile_entities {
            assert!(reg.bounds.contains(s.tile_entities[i].pos));
        }
    }
    assert_eq!(out.iter().map(|r| r.tile_entities.len()).sum::<usize>(), s.tile_entities.len());
}

#[test]
fn max_span_limits_content_extent() {
    let s = Structure::from_litematic(&synthetic(11)).unwrap();
    let r = run(&s, &PartitionParams { max_span: Some(8), ..Default::default() });
    for reg in &r.regions {
        let c = reg.content.unwrap().size();
        assert!(c.x <= 8 && c.z <= 8, "{c}");
    }
}

#[test]
fn errors() {
    let s = Structure::from_litematic(&synthetic(1)).unwrap();
    let res = BlockItemResolver::default();
    let never = AtomicBool::new(false);
    let p = PartitionParams { capacity: 1, ..Default::default() };
    assert!(matches!(split(&s, &p, &res, &|_| {}, &never), Err(SplitError::CapacityTooSmall(1))));
    let cancelled = AtomicBool::new(true);
    assert!(matches!(split(&s, &PartitionParams::default(), &res, &|_| {}, &cancelled), Err(SplitError::Cancelled)));
}

#[test]
fn region_names_widen_past_999() {
    assert_eq!(region_names(2), ["Region_001", "Region_002"]);
    assert_eq!(region_names(1000)[999], "Region_1000");
}

#[test]
fn sample_schematics_split_exactly() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../shématics");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "litematic") {
            continue;
        }
        let s = Structure::from_litematic(&Litematic::read(&path).unwrap()).unwrap();
        for cap in [1728, 100, 20] {
            check(&s, cap, &format!("sample_{cap}.litematic"));
        }
    }
}

#[test]
fn sectors_keep_regions_walkable() {
    // A solid block 8 high: sectors are columns from the ground up, each
    // standing on the ground (nothing floats).
    let mut s = synthetic_block(32, 8, 32);
    let res = BlockItemResolver::default();
    let never = AtomicBool::new(false);
    let p = PartitionParams { capacity: 27, ..PartitionParams::default() };
    let r = split(&s, &p, &res, &|_| {}, &never).unwrap();
    assert!(r.regions.len() > 2);
    for reg in &r.regions {
        assert_eq!(reg.content.unwrap().size().y, 8, "{} is not a column", reg.name);
        assert!(reg.islands.is_empty());
    }
    // A block in the air is a floating island.
    s.positions.push(IVec3::new(5, 11, 5));
    s.states.push(1);
    let r = split(&s, &p, &res, &|_| {}, &never).unwrap();
    assert_eq!(r.regions.iter().map(|x| x.islands.len()).sum::<usize>(), 1);
}

/// A solid box of stone and planks alternating, with air above.
fn synthetic_block(dx: i32, dy: i32, dz: i32) -> Structure {
    let mut positions = Vec::new();
    let mut states = Vec::new();
    for y in 0..dy {
        for z in 0..dz {
            for x in 0..dx {
                positions.push(IVec3::new(x, y, z));
                states.push(1 + ((x + y + z) % 2) as u32);
            }
        }
    }
    Structure {
        palette: vec![
            BlockState::air(),
            BlockState::simple("minecraft:stone"),
            BlockState::simple("minecraft:oak_planks"),
        ],
        positions,
        states,
        source_boxes: vec![litestudio_schematic::BlockBox::new(IVec3::ZERO, IVec3::new(dx, dy + 4, dz))],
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

#[test]
fn invalid_parameters_are_rejected() {
    let s = synthetic_block(4, 2, 4);
    let res = BlockItemResolver::default();
    let never = AtomicBool::new(false);
    let try_split = |p: PartitionParams| split(&s, &p, &res, &|_| {}, &never);
    for fill in [0.0, -0.5, 1.01, f32::NAN, f32::INFINITY] {
        let p = PartitionParams { fill_targets: vec![0.95, fill], ..Default::default() };
        assert!(matches!(try_split(p), Err(SplitError::InvalidFillTarget(_))), "{fill}");
    }
    let p = PartitionParams { max_span: Some(0), ..Default::default() };
    assert!(matches!(try_split(p), Err(SplitError::InvalidMaxSpan)));
    let p = PartitionParams { fill_targets: vec![1.0], max_span: Some(1), capacity: 2, ..Default::default() };
    assert!(try_split(p).is_ok());
    assert!(SplitError::CapacityTooSmall(1).to_string().contains("2 slots"));
}

#[test]
fn a_block_over_capacity_is_reported() {
    // A potted plant needs 2 slots (pot + plant): more than a capacity of 1,
    // which `split` refuses but the partitioner must not accept silently.
    let mut s = synthetic_block(1, 1, 1);
    s.palette.push(BlockState::simple("minecraft:potted_poppy"));
    s.states[0] = 3;
    let params = PartitionParams { capacity: 1, ..Default::default() };
    let table = MaterialTable::build(&s.palette, &BlockItemResolver::default());
    let root = s.bounds().unwrap();
    let grid = Grid::new(root, &s.positions);
    let ctx = partition::Ctx {
        grid: &grid,
        positions: &s.positions,
        states: &s.states,
        table: &table,
        params: &params,
        cancel: &AtomicBool::new(false),
        done_blocks: &std::sync::atomic::AtomicU64::new(0),
    };
    let err = ctx.run(root, 0.95).err().expect("over capacity");
    assert!(matches!(err, SplitError::BlockOverCapacity { at: IVec3::ZERO, slots: 2, capacity: 1 }), "{err}");
}

#[test]
fn air_under_the_build_is_not_ground() {
    // The selection starts 3 blocks below the lowest block: the build still
    // stands on the ground.
    let mut s = synthetic_block(32, 8, 32);
    s.source_boxes = vec![litestudio_schematic::BlockBox::new(IVec3::new(0, -3, 0), IVec3::new(32, 12, 32))];
    let r = run(&s, &PartitionParams { capacity: 27, ..Default::default() });
    assert!(r.regions.len() > 2);
    assert!(r.regions.iter().all(|reg| reg.islands.is_empty()), "nothing floats");
}

#[test]
fn a_huge_bounding_box_is_rejected_before_allocating() {
    let mut s = synthetic_block(1, 1, 1);
    let far = IVec3::new(100_000, 0, 100_000);
    s.positions.push(far);
    s.states.push(1);
    s.source_boxes.push(litestudio_schematic::BlockBox::new(far, far + IVec3::ONE));
    let res = BlockItemResolver::default();
    let err = split(&s, &PartitionParams::default(), &res, &|_| {}, &AtomicBool::new(false)).expect_err("too large");
    assert!(matches!(err, SplitError::TooLarge(size) if size == IVec3::new(100_001, 5, 100_001)), "{err}");
}
