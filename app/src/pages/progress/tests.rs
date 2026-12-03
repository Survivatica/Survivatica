//! End to end: a build partly made in a synthetic world save, read back,
//! aligned and compared with its schematic.

use std::sync::atomic::AtomicBool;

use glam::IVec3;
use litestudio_compare::{CompareOptions, Mirror, Rotation, Transform, compare, find_alignment};
use litestudio_schematic::{BlockBox, BlockState, Metadata, Structure};
use litestudio_world::{AreaReader, Dimension, World, testutil};

/// A small house: stone brick floor, plank walls with glass, stairs roof, a chest.
fn house() -> Structure {
    let mut blocks: Vec<(IVec3, BlockState)> = Vec::new();
    let (w, h, d) = (9, 6, 7);
    for x in 0..w {
        for z in 0..d {
            blocks.push((IVec3::new(x, 0, z), BlockState::simple("stone_bricks")));
            let edge = x == 0 || z == 0 || x == w - 1 || z == d - 1;
            for y in 1..h - 1 {
                if edge {
                    let window = y == 2 && (x % 3 == 1 || z % 3 == 1);
                    blocks.push((IVec3::new(x, y, z), BlockState::simple(if window { "glass" } else { "oak_planks" })));
                }
            }
            let facing = if z < d / 2 { "north" } else { "south" };
            blocks.push((
                IVec3::new(x, h - 1, z),
                BlockState::new("oak_stairs", [("facing", facing), ("half", "bottom")]),
            ));
        }
    }
    blocks.push((IVec3::new(2, 1, 2), BlockState::new("chest", [("facing", "east"), ("type", "single")])));
    blocks.push((IVec3::new(6, 1, 4), BlockState::simple("crafting_table")));
    let mut palette = vec![BlockState::air()];
    let states = blocks
        .iter()
        .map(|(_, s)| {
            palette.iter().position(|p| p == s).unwrap_or_else(|| {
                palette.push(s.clone());
                palette.len() - 1
            }) as u32
        })
        .collect();
    Structure {
        palette,
        positions: blocks.iter().map(|(p, _)| *p).collect(),
        states,
        source_boxes: vec![BlockBox::new(IVec3::ZERO, IVec3::new(w, h, d))],
        tile_entities: Vec::new(),
        entities: Vec::new(),
        block_ticks: Vec::new(),
        fluid_ticks: Vec::new(),
        version: 7,
        sub_version: None,
        data_version: 0,
        metadata: Metadata::default(),
    }
}

#[test]
fn progress_read_from_a_world_save() {
    let base = house();
    // Placed rotated and mirrored far from the origin, on terrain.
    let placed = Transform::new(Rotation::R90, Mirror::Z, IVec3::new(1000, 70, -500));
    let mut world: Vec<(IVec3, BlockState)> = Vec::new();
    for x in 980..1020 {
        for z in -520..-480 {
            for y in 62..69 {
                world.push((IVec3::new(x, y, z), BlockState::simple("stone")));
            }
            world.push((IVec3::new(x, 69, z), BlockState::simple("grass_block")));
        }
    }
    // Two thirds built, and 3 blocks wrong.
    let (mut built, mut wrong) = (0, 0);
    for (i, (&p, &s)) in base.positions.iter().zip(&base.states).enumerate() {
        let state = placed.apply_state(&base.palette[s as usize]);
        let at = placed.apply_pos(p);
        if i % 3 == 2 {
            continue;
        }
        if i % 50 == 7 {
            world.push((at, BlockState::simple("dirt")));
            wrong += 1;
        } else {
            world.push((at, state));
            built += 1;
        }
    }
    let dir = std::env::temp_dir().join(format!("litestudio-progress-world-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    testutil::write_world(&dir, &world, 1_700_000_000);

    let w = World::open(&dir).unwrap();
    let region = w.region_dir(Dimension::Overworld).unwrap();
    // Approximate position, a few blocks off, with a margin.
    let (center, margin) = (IVec3::new(1003, 70, -497), 12);
    let half = 9 / 2 + 1 + margin;
    let area = BlockBox::new(
        IVec3::new(center.x - half, center.y - margin, center.z - half),
        IVec3::new(center.x + half, center.y + 6 + margin, center.z + half),
    );
    let mut reader = AreaReader::new(&region, area);
    let report = reader.refresh(&AtomicBool::new(false)).unwrap();
    assert_eq!(report.failed, 0);
    let capture = reader.structure("test");

    let options = CompareOptions::default();
    let candidates = find_alignment(&base, &capture, &options, &AtomicBool::new(false));
    let best = candidates.first().expect("aligned").transform;
    let cmp = compare(&base, &capture, &best, &options);
    assert_eq!((cmp.stats.built, cmp.stats.wrong), (built, wrong), "transform {}", best.describe());
    // The capture → base transform maps the world back onto the schematic.
    let world_pos = placed.apply_pos(IVec3::new(2, 1, 2));
    assert_eq!(best.apply_pos(world_pos - area.min), IVec3::new(2, 1, 2));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A placement read back from the alignment of a world area gives the
/// placement again (what "Follow as a project" records).
#[test]
fn placement_comes_back_from_the_alignment() {
    let bounds = BlockBox::new(IVec3::ZERO, IVec3::new(7, 4, 3));
    for rotation in Rotation::ALL {
        for mirror in [Mirror::None, Mirror::X, Mirror::Z] {
            let placed = Transform::new(rotation, mirror, IVec3::new(-120, 64, 300));
            let world = placed.apply_box(&bounds);
            let area_min = world.min - IVec3::splat(4);
            // What the page finds: capture (area coordinates) → schematic.
            let inv = placed.inverse();
            let found = Transform::new(inv.rotation, inv.mirror, inv.offset + inv.orient_pos(area_min));
            let back = super::placement_of(&found, area_min);
            for p in [IVec3::ZERO, IVec3::new(6, 3, 2), IVec3::new(3, 1, 0)] {
                assert_eq!(back.apply_pos(p), placed.apply_pos(p), "{rotation:?} {mirror:?}");
            }
        }
    }
}
