use super::*;
use glam::UVec3;

fn stone() -> BlockState {
    BlockState::simple("stone")
}

fn region(name: &str, position: IVec3, size: IVec3) -> Region {
    let mut r = Region::new(name, IVec3::ZERO, size.abs().as_uvec3());
    r.position = position;
    r.size = size;
    r
}

#[test]
fn negative_sizes_use_the_min_corner() {
    let mut r = region("r", IVec3::new(7, 0, 0), IVec3::new(-8, 2, 3));
    assert_eq!(r.min_corner(), IVec3::new(0, 0, 0));
    r.palette.push(stone());
    let i = r.index(UVec3::new(7, 1, 2));
    r.blocks[i] = 1;
    let lit = Litematic {
        version: 6,
        sub_version: None,
        data_version: 3218,
        metadata: Metadata::default(),
        regions: vec![r],
    };
    let s = Structure::from_litematic(&lit).unwrap();
    assert_eq!(s.positions, vec![IVec3::new(7, 1, 2)]);
}

#[test]
fn identical_overlaps_merge_and_conflicts_fail() {
    let mut a = region("a", IVec3::ZERO, IVec3::splat(2));
    a.palette.push(stone());
    a.blocks[0] = 1;
    let b = a.clone();
    let mut lit = Litematic {
        version: 6,
        sub_version: Some(1),
        data_version: 1,
        metadata: Metadata::default(),
        regions: vec![a, b],
    };
    assert_eq!(Structure::from_litematic(&lit).unwrap().block_count(), 1);
    lit.regions[1].palette[1] = BlockState::simple("dirt");
    assert!(matches!(Structure::from_litematic(&lit), Err(Error::Overlap(_))));
}

#[test]
fn write_then_read_round_trips_blocks_and_extras() {
    let mut r = region("r", IVec3::new(5, 5, 5), IVec3::new(-4, 3, -2));
    r.palette.push(stone());
    r.palette.push(BlockState::new("chest", [("facing", "north")]));
    for (i, b) in r.blocks.iter_mut().enumerate() {
        *b = (i % 3) as u32;
    }
    let mut te = Compound::new();
    te.insert("id".into(), Tag::String("minecraft:chest".into()));
    for k in ["x", "y", "z"] {
        te.insert(k.into(), Tag::Int(1));
    }
    r.tile_entities.push(te);
    let mut e = Compound::new();
    e.insert("id".into(), Tag::String("minecraft:armor_stand".into()));
    e.insert(
        "Pos".into(),
        Tag::List(List {
            element_type: tag_id::DOUBLE,
            items: vec![Tag::Double(-0.5), Tag::Double(1.0), Tag::Double(-1.5)],
        }),
    );
    r.entities.push(e);
    let lit = Litematic {
        version: 7,
        sub_version: Some(1),
        data_version: 4189,
        metadata: Metadata::default(),
        regions: vec![r],
    };
    let s = Structure::from_litematic(&lit).unwrap();

    let out = OutputRegion {
        name: "all".into(),
        bounds: s.bounds().unwrap(),
        blocks: (0..s.block_count() as u32).collect(),
        tile_entities: vec![0],
        entities: vec![0],
        block_ticks: vec![],
        fluid_ticks: vec![],
    };
    let dir = std::env::temp_dir().join(format!("litestudio-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rt.litematic");
    s.to_litematic(&[out], Metadata::default()).unwrap().write(&path).unwrap();
    let back = Structure::from_litematic(&Litematic::read(&path).unwrap()).unwrap();
    std::fs::remove_dir_all(&dir).ok();

    let set = |s: &Structure| {
        let mut v: Vec<_> = s
            .positions
            .iter()
            .zip(&s.states)
            .map(|(p, &st)| (pos_key(*p), s.palette[st as usize].to_string()))
            .collect();
        v.sort();
        v
    };
    assert_eq!(set(&s), set(&back));
    assert_eq!(back.tile_entities[0].pos, s.tile_entities[0].pos);
    assert_eq!(back.entities[0].pos, s.entities[0].pos);
    assert_eq!((back.data_version, back.version), (4189, 7));
}

#[test]
fn source_regions_round_trip_blocks() {
    let mut a = region("a", IVec3::ZERO, IVec3::new(2, 1, 1));
    a.palette.push(stone());
    a.blocks = vec![1, 1];
    let mut b = region("b", IVec3::new(5, 0, 0), IVec3::new(-2, 1, 1));
    b.palette.push(BlockState::simple("dirt"));
    b.blocks = vec![1, 0];
    let lit = Litematic {
        version: 7,
        sub_version: Some(1),
        data_version: 1,
        metadata: Metadata::default(),
        regions: vec![a, b],
    };
    let s = Structure::from_litematic(&lit).unwrap();
    let regions = s.source_output_regions(&["a".into(), "b".into()]);
    assert_eq!(regions.iter().map(|r| r.blocks.len()).collect::<Vec<_>>(), vec![2, 1]);
    let back = Structure::from_litematic(&s.to_litematic(&regions, Metadata::default()).unwrap()).unwrap();
    assert_eq!(back.block_count(), 3);
    assert_eq!(back.source_boxes, s.source_boxes);
}

#[test]
fn cave_air_and_void_air_are_air() {
    use crate::{BlockState, Litematic, Region};
    let mut region = Region::new("r", IVec3::ZERO, glam::UVec3::new(3, 1, 1));
    region.palette = vec![
        BlockState::air(),
        BlockState::simple("minecraft:void_air"),
        BlockState::simple("minecraft:cave_air"),
        BlockState::simple("minecraft:stone"),
    ];
    region.blocks = vec![1, 2, 3];
    let lit = Litematic {
        version: 6,
        sub_version: None,
        data_version: 0,
        metadata: Default::default(),
        regions: vec![region],
    };
    let s = Structure::from_litematic(&lit).unwrap();
    assert_eq!(s.block_count(), 1);
    assert_eq!(s.palette[s.states[0] as usize].name(), "stone");
}

#[test]
fn identical_overlaps_keep_one_tile_entity_and_tick_per_position() {
    let mut a = region("a", IVec3::ZERO, IVec3::splat(2));
    a.palette.push(BlockState::simple("chest"));
    a.blocks[0] = 1;
    let mut te = Compound::new();
    te.insert("id".into(), Tag::String("minecraft:chest".into()));
    for k in ["x", "y", "z"] {
        te.insert(k.into(), Tag::Int(0));
    }
    a.tile_entities.push(te.clone());
    a.block_ticks.push(te.clone());
    a.fluid_ticks.push(te);
    let b = a.clone();
    let lit = Litematic {
        version: 7,
        sub_version: Some(1),
        data_version: 1,
        metadata: Metadata::default(),
        regions: vec![a, b],
    };
    let s = Structure::from_litematic(&lit).unwrap();
    assert_eq!(s.block_count(), 1);
    assert_eq!((s.tile_entities.len(), s.block_ticks.len(), s.fluid_ticks.len()), (1, 1, 1));
}

#[test]
fn tile_entities_beyond_the_coordinate_limit_are_rejected() {
    let mut r = region("r", IVec3::ZERO, IVec3::ONE);
    let mut te = Compound::new();
    te.insert("x".into(), Tag::Long(1 << 40));
    te.insert("y".into(), Tag::Int(0));
    te.insert("z".into(), Tag::Int(0));
    r.tile_entities.push(te);
    let lit = Litematic {
        version: 7,
        sub_version: Some(1),
        data_version: 1,
        metadata: Metadata::default(),
        regions: vec![r],
    };
    assert!(matches!(Structure::from_litematic(&lit), Err(Error::Format(_))));
}

#[test]
fn a_block_array_that_does_not_match_the_size_is_an_error_not_a_panic() {
    let mut r = region("r", IVec3::ZERO, IVec3::splat(2));
    r.blocks.truncate(3);
    let lit = Litematic {
        version: 7,
        sub_version: Some(1),
        data_version: 1,
        metadata: Metadata::default(),
        regions: vec![r],
    };
    assert!(matches!(Structure::from_litematic(&lit), Err(Error::Format(_))));
}
