use std::sync::atomic::AtomicBool;

use glam::{DVec3, IVec3};
use litestudio_nbt::Compound;
use litestudio_schematic::{BlockBox, BlockState, Placed, Structure};

use crate::{Analysis, Config, Doubt, analyse};

/// A structure built from a closure giving the block at each position of `size`.
fn build(size: IVec3, block: impl Fn(IVec3) -> Option<&'static str>) -> Structure {
    let mut palette = vec![BlockState::air()];
    let (mut positions, mut states) = (Vec::new(), Vec::new());
    for y in 0..size.y {
        for z in 0..size.z {
            for x in 0..size.x {
                let p = IVec3::new(x, y, z);
                let Some(spec) = block(p) else { continue };
                let state = match spec.split_once('[') {
                    Some((id, props)) => {
                        let props = props.trim_end_matches(']').split(',').filter_map(|kv| kv.split_once('='));
                        BlockState::new(&format!("minecraft:{id}"), props)
                    }
                    None => BlockState::simple(&format!("minecraft:{spec}")),
                };
                let i = palette.iter().position(|b| *b == state).unwrap_or_else(|| {
                    palette.push(state);
                    palette.len() - 1
                });
                positions.push(p);
                states.push(i as u32);
            }
        }
    }
    Structure {
        palette,
        positions,
        states,
        source_boxes: vec![BlockBox::new(IVec3::ZERO, size)],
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

fn run(s: &Structure, cfg: Config) -> Analysis {
    analyse(s, &cfg, &AtomicBool::new(false)).unwrap()
}

fn index(s: &Structure, p: IVec3) -> usize {
    s.positions.iter().position(|&q| q == p).unwrap_or_else(|| panic!("no block at {p}"))
}

/// Ground of stone at y = 0 over 20 × 20, and a house on it: walls x 3..=11,
/// z 3..=11, y 1..=8; floor between storeys at y = 4; flat roof at y = 8; a
/// partition at x = 7 on the ground floor; a door at (3, 1..=2, 7);
/// furniture; glass windows.
fn house(p: IVec3, extra: &dyn Fn(IVec3) -> Option<Option<&'static str>>) -> Option<&'static str> {
    if let Some(b) = extra(p) {
        return b;
    }
    let (x, y, z) = (p.x, p.y, p.z);
    if y == 0 {
        return Some("stone");
    }
    let inx = (3..=11).contains(&x);
    let inz = (3..=11).contains(&z);
    if !(inx && inz) || y > 8 {
        return None;
    }
    let wall = x == 3 || x == 11 || z == 3 || z == 11;
    if wall {
        if x == 3 && z == 7 && y == 1 {
            return Some("oak_door[half=lower,facing=west]");
        }
        if x == 3 && z == 7 && y == 2 {
            return Some("oak_door[half=upper,facing=west]");
        }
        if z == 3 && y == 2 && x == 5 {
            return Some("glass");
        }
        return Some("cobblestone");
    }
    if y == 8 || y == 4 {
        // Roof, floor between storeys (a hole for the ladder at (9, 4, 9)).
        if y == 4 && x == 9 && z == 9 {
            return Some("ladder[facing=north]");
        }
        return Some("oak_planks");
    }
    if x == 7 && y < 4 {
        // Partition with an opening at z = 5.
        return if z == 5 && y < 3 { None } else { Some("stone_bricks") };
    }
    match (x, y, z) {
        (5, 1, 5) => Some("chest[facing=north]"),
        (5, 1, 9) => Some("crafting_table"),
        (9, 1, 5) => Some("bookshelf"),
        (9, 2, 5) => Some("bookshelf"),
        (9, 1, 9) | (9, 2, 9) | (9, 3, 9) => Some("ladder[facing=north]"),
        (6, 5, 6) => Some("oak_fence"),
        (6, 6, 6) => Some("oak_pressure_plate"),
        (8, 5, 8) => Some("red_carpet"),
        (4, 3, 4) => Some("lantern[hanging=true]"),
        _ => None,
    }
}

fn plain_house() -> Structure {
    build(IVec3::new(20, 12, 20), |p| house(p, &|_| None))
}

fn removed(s: &Structure, r: &crate::Removal, p: IVec3) -> bool {
    r.remove[index(s, p)]
}

#[test]
fn a_closed_house_is_emptied_down_to_its_shell() {
    let s = plain_house();
    let a = run(&s, Config::default());
    assert_eq!(a.zones.len(), 1, "one building: {:?}", a.zones);
    let z = &a.zones[0];
    assert!(z.is_sure(), "{z:?}");
    let r = a.default_removal(&s);
    for p in [
        IVec3::new(5, 1, 5),  // chest
        IVec3::new(5, 1, 9),  // crafting table
        IVec3::new(9, 2, 5),  // bookshelf
        IVec3::new(9, 2, 9),  // ladder
        IVec3::new(6, 5, 6),  // fence
        IVec3::new(8, 5, 8),  // carpet
        IVec3::new(4, 3, 4),  // lantern
        IVec3::new(7, 2, 8),  // partition
        IVec3::new(6, 4, 6),  // floor between storeys
        IVec3::new(4, 4, 10), // its edge against the wall
    ] {
        assert!(removed(&s, &r, p), "{p} should go");
    }
    for p in [
        IVec3::new(3, 2, 5),  // outer wall
        IVec3::new(5, 2, 3),  // window
        IVec3::new(3, 1, 7),  // door
        IVec3::new(6, 8, 6),  // roof
        IVec3::new(6, 0, 6),  // ground under the house (its floor)
        IVec3::new(11, 4, 6), // outer wall at the floor level
    ] {
        assert!(!removed(&s, &r, p), "{p} is the shell");
    }
}

#[test]
fn options_keep_inner_walls_and_floors() {
    let s = plain_house();
    let cfg = Config { inner_walls: false, floors: false, ..Config::default() };
    let r = run(&s, cfg).default_removal(&s);
    assert!(!removed(&s, &r, IVec3::new(7, 2, 8)), "partition kept");
    assert!(!removed(&s, &r, IVec3::new(6, 4, 6)), "floor kept");
    assert!(removed(&s, &r, IVec3::new(5, 1, 5)), "furniture still goes");
}

#[test]
fn an_open_doorway_still_closes_the_house() {
    // No door: an empty 1 × 2 doorway.
    let s = build(IVec3::new(20, 12, 20), |p| {
        house(p, &|p| (p.x == 3 && p.z == 7 && (1..=2).contains(&p.y)).then_some(None))
    });
    let a = run(&s, Config::default());
    assert_eq!(a.zones.len(), 1);
    assert!(a.zones[0].is_sure(), "{:?}", a.zones[0]);
    assert!(a.zones[0].openings > 0);
    let r = a.default_removal(&s);
    assert!(removed(&s, &r, IVec3::new(5, 1, 5)));
}

#[test]
fn a_hall_with_a_wide_opening_is_kept() {
    // A 4 × 3 arch in the west wall of the ground floor.
    let s = build(IVec3::new(20, 12, 20), |p| {
        house(p, &|p| (p.x == 3 && (5..=8).contains(&p.z) && (1..=3).contains(&p.y)).then_some(None))
    });
    let a = run(&s, Config::default());
    let r = a.default_removal(&s);
    assert!(!removed(&s, &r, IVec3::new(5, 1, 5)), "ground floor is open: the chest stays");
    // A bigger probe sees the arch as a doorway.
    let a4 = run(&s, Config { opening: 4, ..Config::default() });
    let r4 = a4.default_removal(&s);
    assert!(removed(&s, &r4, IVec3::new(5, 1, 9)), "{:?}", a4.zones);
}

#[test]
fn walls_along_an_alley_are_kept() {
    // Two closed boxes 2 blocks apart (an alley open to the sky).
    let s = build(IVec3::new(24, 10, 12), |p| {
        if p.y == 0 {
            return Some("stone");
        }
        if p.y > 6 || !(2..=9).contains(&p.z) {
            return None;
        }
        for x0 in [2, 12] {
            let x1 = x0 + 8;
            if (x0..=x1).contains(&p.x) {
                let wall = p.x == x0 || p.x == x1 || p.z == 2 || p.z == 9 || p.y == 6;
                return wall.then_some("bricks");
            }
        }
        None
    });
    let a = run(&s, Config::default());
    assert_eq!(a.zones.len(), 2);
    let r = a.default_removal(&s);
    assert!(!removed(&s, &r, IVec3::new(10, 3, 5)), "wall on the alley");
    assert!(!removed(&s, &r, IVec3::new(12, 3, 5)), "wall on the alley");
    assert_eq!(r.removed, 0, "empty houses: nothing inside");
}

#[test]
fn a_large_closed_room_is_unsure() {
    let s = plain_house();
    let a = run(&s, Config { large_room: 100, ..Config::default() });
    assert_eq!(a.zones[0].doubt, Some(Doubt::Large));
    let r = a.default_removal(&s);
    assert_eq!(r.removed, 0, "unsure zones stay by default");
    let all = a.removal(&s, |_| true);
    assert!(all.removed > 0);
    assert_eq!(a.zone_at(IVec3::new(5, 1, 5)), Some(0), "the chest belongs to the zone");
    assert_eq!(a.zone_at(IVec3::new(7, 2, 8)), Some(0), "the partition too");
}

#[test]
fn thick_walls_keep_their_inner_layer() {
    let s = build(IVec3::new(16, 10, 16), |p| {
        if p.y == 0 {
            return Some("stone");
        }
        let (inx, inz) = ((2..=12).contains(&p.x), (2..=12).contains(&p.z));
        if !(inx && inz) || p.y > 6 {
            return None;
        }
        let d = (p.x - 2).min(12 - p.x).min(p.z - 2).min(12 - p.z);
        if d <= 1 || p.y == 6 {
            return Some("stone_bricks");
        }
        (p.x == 7 && p.z == 7 && p.y == 1).then_some("oak_stairs")
    });
    let a = run(&s, Config::default());
    let r = a.default_removal(&s);
    assert!(removed(&s, &r, IVec3::new(7, 1, 7)));
    assert!(!removed(&s, &r, IVec3::new(3, 3, 7)), "inner layer of the wall");
    assert_eq!(r.removed, 1);
}

#[test]
fn entities_inside_go_too() {
    let mut s = plain_house();
    let entity = |x: f64, y: f64, z: f64| Placed { pos: DVec3::new(x, y, z), data: Compound::default() };
    s.entities = vec![entity(6.5, 1.0, 6.5), entity(15.5, 1.0, 15.5)];
    let r = run(&s, Config::default()).default_removal(&s);
    assert_eq!(r.remove_entities, vec![true, false]);
    let kept = r.kept(&s);
    assert_eq!(kept.entities.len(), 1);
    assert_eq!(kept.block_count(), s.block_count() - r.removed);
}

#[test]
fn containers_can_stay() {
    let mut s = plain_house();
    let chest = IVec3::new(5, 1, 5);
    s.tile_entities.push(Placed { pos: chest, data: Compound::default() });
    let r = run(&s, Config { keep_containers: true, ..Config::default() }).default_removal(&s);
    assert!(!removed(&s, &r, chest));
    assert!(removed(&s, &r, IVec3::new(5, 1, 9)), "the crafting table has no contents");
}
