use std::sync::atomic::AtomicBool;

use glam::IVec3;
use litestudio_nbt::Compound;
use litestudio_schematic::{BlockBox, BlockState, Placed, Structure};

use crate::{Config, Ground, analyse};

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

fn run(s: &Structure, cfg: Config) -> crate::Analysis {
    analyse(s, &cfg, &AtomicBool::new(false)).unwrap()
}

fn removed_at(s: &Structure, a: &crate::Analysis, p: IVec3) -> bool {
    let i = s.positions.iter().position(|&q| q == p).expect("a block there");
    a.remove[i]
}

/// 12×12 ground of stone up to y = 7 with grass on top, air above up to 12.
fn ground(x: i32, y: i32, z: i32) -> Option<&'static str> {
    let _ = (x, z);
    match y {
        0..=6 => Some("stone"),
        7 => Some("grass_block"),
        _ => None,
    }
}

#[test]
fn flat_ground_keeps_only_its_skin() {
    let s = build(IVec3::new(12, 12, 12), |p| ground(p.x, p.y, p.z));
    let a = run(&s, Config { skin: 2, ..Config::default() });
    // Kept: grass (7) and one layer of stone (6); the rest goes, sides and
    // underside included (outside the schematic counts as ground).
    assert_eq!(a.removed, 12 * 12 * 6);
    assert!(!removed_at(&s, &a, IVec3::new(0, 6, 0)));
    assert!(removed_at(&s, &a, IVec3::new(0, 5, 0)));
    assert!(removed_at(&s, &a, IVec3::new(0, 0, 11)));

    let a1 = run(&s, Config { skin: 1, ..Config::default() });
    assert_eq!(a1.removed, 12 * 12 * 7, "skin 1: only the grass stays");
}

#[test]
fn a_tunnel_keeps_its_walls() {
    // Tunnel at y = 3..=4, z = 5, dug from x = 0 (a hole in the surface at x = 0).
    let s = build(IVec3::new(12, 12, 12), |p| {
        let shaft = p.x == 0 && p.z == 5 && p.y >= 3;
        let tunnel = p.z == 5 && (3..=4).contains(&p.y) && p.x < 10;
        if shaft || tunnel { None } else { ground(p.x, p.y, p.z) }
    });
    let a = run(&s, Config { skin: 1, ..Config::default() });
    // Floor, walls and ceiling of the tunnel deep in the ground stay.
    for p in [IVec3::new(8, 2, 5), IVec3::new(8, 3, 4), IVec3::new(8, 4, 6), IVec3::new(8, 5, 5), IVec3::new(10, 3, 5)]
    {
        assert!(!removed_at(&s, &a, p), "{p} borders the tunnel");
    }
    assert!(removed_at(&s, &a, IVec3::new(8, 3, 2)), "away from the tunnel");
    // Diagonals count: the cube skin keeps the edges of the tunnel too.
    assert!(!removed_at(&s, &a, IVec3::new(8, 2, 4)));
}

#[test]
fn a_door_lets_the_air_in() {
    // Underground room (x 3..=7, y 2..=4, z 3..=7) reached by a shaft closed by a trapdoor.
    let s = build(IVec3::new(12, 12, 12), |p| {
        let room = (3..=7).contains(&p.x) && (2..=4).contains(&p.y) && (3..=7).contains(&p.z);
        let shaft = p.x == 5 && p.z == 5 && (5..=6).contains(&p.y);
        if p.x == 5 && p.z == 5 && p.y == 7 {
            return Some("oak_trapdoor[half=top,open=false]");
        }
        if room || shaft { None } else { ground(p.x, p.y, p.z) }
    });
    let a = run(&s, Config { skin: 1, ..Config::default() });
    assert!(!removed_at(&s, &a, IVec3::new(5, 1, 5)), "room floor");
    assert!(!removed_at(&s, &a, IVec3::new(2, 3, 5)), "room wall");
    assert!(!removed_at(&s, &a, IVec3::new(5, 7, 5)), "the trapdoor itself");
}

#[test]
fn sealed_rooms_are_kept_only_when_asked() {
    let s = build(IVec3::new(12, 12, 12), |p| {
        let room = (3..=7).contains(&p.x) && (2..=4).contains(&p.y) && (3..=7).contains(&p.z);
        if room { None } else { ground(p.x, p.y, p.z) }
    });
    let wall = IVec3::new(2, 3, 5);
    let a = run(&s, Config { skin: 1, ..Config::default() });
    assert!(removed_at(&s, &a, wall), "a sealed room is just a cave by default");
    let a = run(&s, Config { skin: 1, min_pocket: 50, ..Config::default() });
    assert!(!removed_at(&s, &a, wall), "75 cells ≥ 50: counted as a room");
    assert_eq!((a.pockets, a.pockets_kept), (1, 1));
    let a = run(&s, Config { skin: 1, min_pocket: 100, ..Config::default() });
    assert!(removed_at(&s, &a, wall));
}

#[test]
fn buildings_keep_their_outside_and_lose_their_hidden_core() {
    // A 5×5×5 solid quartz cube standing on the ground.
    let s = build(IVec3::new(12, 16, 12), |p| {
        if (3..=7).contains(&p.x) && (8..=12).contains(&p.y) && (3..=7).contains(&p.z) {
            Some("quartz_block")
        } else {
            ground(p.x, p.y, p.z)
        }
    });
    let a = run(&s, Config { skin: 1, ..Config::default() });
    assert!(!removed_at(&s, &a, IVec3::new(3, 10, 5)), "face");
    assert!(removed_at(&s, &a, IVec3::new(5, 10, 5)), "hidden core");
    // Grass under the cube is hidden too, except at its edges (diagonal to air).
    assert!(removed_at(&s, &a, IVec3::new(5, 7, 5)));
    assert!(!removed_at(&s, &a, IVec3::new(3, 7, 3)));
}

#[test]
fn water_and_glass_are_see_through() {
    // A pond (y 5..=7) and a glass skylight over a cellar.
    let s = build(IVec3::new(12, 12, 12), |p| {
        let pond = (2..=4).contains(&p.x) && (5..=7).contains(&p.y) && (2..=4).contains(&p.z);
        let cellar = (7..=9).contains(&p.x) && (3..=6).contains(&p.y) && (7..=9).contains(&p.z);
        if pond {
            Some("water[level=0]")
        } else if cellar {
            None
        } else if (7..=9).contains(&p.x) && p.y == 7 && (7..=9).contains(&p.z) {
            Some("glass")
        } else {
            ground(p.x, p.y, p.z)
        }
    });
    let a = run(&s, Config { skin: 1, ..Config::default() });
    assert!(!removed_at(&s, &a, IVec3::new(3, 4, 3)), "pond bed");
    assert!(!removed_at(&s, &a, IVec3::new(8, 2, 8)), "cellar floor under the skylight");
}

#[test]
fn falling_blocks_keep_their_support() {
    // A sand column on an overhang: sand at y 9..=10 over stone pillar.
    let s = build(IVec3::new(12, 14, 12), |p| {
        if p.x == 5 && p.z == 5 && (9..=10).contains(&p.y) { Some("sand") } else { ground(p.x, p.y, p.z) }
    });
    let a = run(&s, Config { skin: 1, ..Config::default() });
    assert!(!removed_at(&s, &a, IVec3::new(5, 9, 5)), "sand touches the air");
    assert!(!removed_at(&s, &a, IVec3::new(5, 7, 5)), "grass under it is kept anyway (diagonal)");

    // Deeper: gravel buried two blocks under the surface, with stone under it.
    let s = build(IVec3::new(12, 12, 12), |p| {
        if p.x == 5 && p.z == 5 && p.y == 6 { Some("gravel") } else { ground(p.x, p.y, p.z) }
    });
    let a = run(&s, Config { skin: 2, ..Config::default() });
    assert!(!removed_at(&s, &a, IVec3::new(5, 6, 5)), "gravel in the skin");
    assert!(!removed_at(&s, &a, IVec3::new(5, 5, 5)), "its support, below the skin");
    assert!(removed_at(&s, &a, IVec3::new(4, 5, 5)));
}

#[test]
fn protections() {
    let mut s = build(IVec3::new(12, 12, 12), |p| {
        if p.x == 5 && p.z == 5 && p.y == 2 { Some("chest") } else { ground(p.x, p.y, p.z) }
    });
    s.tile_entities.push(Placed { pos: IVec3::new(5, 2, 5), data: Compound::new() });
    let chest = IVec3::new(5, 2, 5);
    assert!(!removed_at(&s, &run(&s, Config::default()), chest));
    let a = run(&s, Config { keep_block_entities: false, ..Config::default() });
    assert!(removed_at(&s, &a, chest));

    let a = run(&s, Config { y_max: Some(3), keep_block_entities: false, ..Config::default() });
    assert!(!removed_at(&s, &a, IVec3::new(0, 4, 0)), "above y_max");
    assert!(removed_at(&s, &a, IVec3::new(0, 3, 0)));
}

#[test]
fn applying_the_analysis() {
    let s = build(IVec3::new(12, 12, 12), |p| ground(p.x, p.y, p.z));
    let a = run(&s, Config::default());
    let kept = a.kept(&s);
    let gone = a.removed_only(&s);
    assert_eq!(kept.block_count() + gone.block_count(), s.block_count());
    assert_eq!(gone.block_count(), a.removed);
    let per_state = a.removed_per_state(&s);
    assert_eq!(per_state.iter().sum::<u64>(), a.removed as u64);
}

/// A long cave dug from a shaft at x = 0: lit near the shaft, dark beyond.
fn cave(torch_at: Option<i32>) -> Structure {
    build(IVec3::new(40, 12, 9), move |p| {
        let shaft = p.x == 0 && p.z == 4 && p.y >= 3;
        let tunnel = p.z == 4 && (3..=4).contains(&p.y);
        if torch_at == Some(p.x) && p.z == 4 && p.y == 3 {
            return Some("torch");
        }
        if shaft || tunnel { None } else { ground(p.x, p.y, p.z) }
    })
}

#[test]
fn dark_caves_go_lit_tunnels_stay() {
    let s = cave(None);
    let a = run(&s, Config { skin: 1, ..Config::default() });
    assert!(!removed_at(&s, &a, IVec3::new(5, 2, 4)), "near the entrance: sky light");
    assert!(removed_at(&s, &a, IVec3::new(30, 2, 4)), "deep in the dark");
    assert!(a.dark_cells > 0);
    let a = run(&s, Config { skin: 1, min_light: 0, ..Config::default() });
    assert!(!removed_at(&s, &a, IVec3::new(30, 2, 4)), "without light, any reachable air counts");

    let s = cave(Some(30));
    let a = run(&s, Config { skin: 1, ..Config::default() });
    assert!(!removed_at(&s, &a, IVec3::new(30, 2, 4)), "a torch makes it a used tunnel");
    assert!(!removed_at(&s, &a, IVec3::new(39, 5, 4)), "lit up to its end");
}

#[test]
fn sealed_rooms_with_a_light_stay() {
    let s = build(IVec3::new(12, 12, 12), |p| {
        let room = (3..=7).contains(&p.x) && (2..=4).contains(&p.y) && (3..=7).contains(&p.z);
        if p == IVec3::new(5, 2, 5) {
            Some("lantern")
        } else if room {
            None
        } else {
            ground(p.x, p.y, p.z)
        }
    });
    let a = run(&s, Config { skin: 1, ..Config::default() });
    assert!(!removed_at(&s, &a, IVec3::new(2, 3, 5)), "wall of a lit room");
    // Natural lights do not count.
    let s = build(IVec3::new(12, 12, 12), |p| {
        let room = (3..=7).contains(&p.x) && (2..=4).contains(&p.y) && (3..=7).contains(&p.z);
        if p == IVec3::new(5, 2, 5) {
            Some("lava[level=0]")
        } else if room {
            None
        } else {
            ground(p.x, p.y, p.z)
        }
    });
    let a = run(&s, Config { skin: 1, ..Config::default() });
    assert!(removed_at(&s, &a, IVec3::new(2, 3, 5)), "a lava cave is still a cave");
}

/// An island cut out of its terrain: a stone mound (x, z 6..=13, y 2..=5)
/// with a grass top, a pier at y 5 reaching the edge, nothing around or under.
fn island(p: IVec3) -> Option<&'static str> {
    let on_island = (6..=13).contains(&p.x) && (6..=13).contains(&p.z);
    if on_island && (2..=4).contains(&p.y) {
        Some("stone")
    } else if on_island && p.y == 5 {
        Some("grass_block")
    } else if p.z == 9 && p.x < 6 && p.y == 5 {
        Some("oak_planks")
    } else {
        None
    }
}

#[test]
fn islands_cut_out_of_their_terrain() {
    let s = build(IVec3::new(20, 12, 20), island);
    let a = run(&s, Config { skin: 1, ..Config::default() });
    // The edge meets the void at y 5: everything below is underground.
    assert_eq!(a.ground_y, Some(5));
    assert!(removed_at(&s, &a, IVec3::new(6, 2, 9)), "side of the mound, below the ground");
    assert!(removed_at(&s, &a, IVec3::new(9, 2, 9)), "underside");
    assert!(!removed_at(&s, &a, IVec3::new(6, 5, 9)), "surface");
    assert!(!removed_at(&s, &a, IVec3::new(0, 5, 9)), "pier");

    let a = run(&s, Config { skin: 1, ground: Ground::None, ..Config::default() });
    assert!(!removed_at(&s, &a, IVec3::new(6, 2, 9)), "floating build: the sides are seen");
    assert!(!removed_at(&s, &a, IVec3::new(9, 2, 9)), "and the underside");

    let a = run(&s, Config { skin: 1, ground: Ground::At(3), ..Config::default() });
    assert!(removed_at(&s, &a, IVec3::new(6, 2, 9)));
    assert!(!removed_at(&s, &a, IVec3::new(6, 4, 9)), "above the chosen level");
}

#[test]
fn candles_and_pickles_stay_within_light_range() {
    let catalog = litestudio_materials::BlockCatalog::embedded();
    let light = |spec: &str, props: &[(&str, &str)]| {
        crate::emitted_light(&BlockState::new(&format!("minecraft:{spec}"), props.iter().copied()), catalog)
    };
    assert_eq!(light("candle", &[("candles", "4"), ("lit", "true")]), 12);
    assert_eq!(light("candle", &[("candles", "6"), ("lit", "true")]), 12, "clamped to 4 candles");
    assert_eq!(light("white_candle", &[("candles", "200"), ("lit", "true")]), 12);
    assert_eq!(light("candle", &[("candles", "0"), ("lit", "true")]), 3, "at least one candle");
    assert_eq!(light("sea_pickle", &[("pickles", "4"), ("waterlogged", "true")]), 15);
    assert_eq!(light("sea_pickle", &[("pickles", "250"), ("waterlogged", "true")]), 15);
    assert!(light("light", &[("level", "99")]) <= 15);

    // A room lit by an out-of-range candle stack must not panic.
    let s = build(IVec3::new(12, 12, 12), |p| {
        let room = (3..=7).contains(&p.x) && (2..=4).contains(&p.y) && (3..=7).contains(&p.z);
        if p == IVec3::new(5, 2, 5) {
            Some("candle[candles=6,lit=true,waterlogged=false]")
        } else if room {
            None
        } else {
            ground(p.x, p.y, p.z)
        }
    });
    let a = run(&s, Config { skin: 1, ..Config::default() });
    assert!(!removed_at(&s, &a, IVec3::new(2, 3, 5)), "wall of a candle-lit room");
}

#[test]
fn above_the_schematic_is_open_sky() {
    // Terrain cropped tightly: grass on the top layer, no air above.
    let s = build(IVec3::new(16, 8, 16), |p| if p.y == 7 { Some("grass_block") } else { Some("stone") });
    let a = run(&s, Config { skin: 1, ..Config::default() });
    assert_eq!(a.removed, 16 * 16 * 7, "the grass top stays, the stone under it goes");
    assert!(!removed_at(&s, &a, IVec3::new(4, 7, 4)));
    assert!(removed_at(&s, &a, IVec3::new(4, 6, 4)));
    assert_eq!(a.open_cells, 0, "the sky layer is not counted");

    // A flat roof over a lit room, roof on the top layer.
    let s = build(IVec3::new(8, 5, 8), |p| {
        let room = (2..=5).contains(&p.x) && (1..=3).contains(&p.y) && (2..=5).contains(&p.z);
        if p == IVec3::new(3, 1, 3) {
            Some("torch")
        } else if room {
            None
        } else {
            Some("stone_bricks")
        }
    });
    let a = run(&s, Config { skin: 1, ground: Ground::None, ..Config::default() });
    assert!(!removed_at(&s, &a, IVec3::new(0, 4, 0)), "roof under the sky");
    assert!(!removed_at(&s, &a, IVec3::new(1, 2, 3)), "wall of the lit room");
}

#[test]
fn out_of_range_settings_are_clamped() {
    let s = build(IVec3::new(12, 12, 12), |p| ground(p.x, p.y, p.z));
    let skin1 = run(&s, Config { skin: 1, ..Config::default() });
    let skin0 = run(&s, Config { skin: 0, ..Config::default() });
    assert_eq!(skin0.removed, skin1.removed, "skin 0 behaves like skin 1");
    let lit = run(&s, Config { min_light: 15, ..Config::default() });
    let over = run(&s, Config { min_light: 200, ..Config::default() });
    assert_eq!(over.removed, lit.removed, "min_light above 15 behaves like 15");
    assert!(over.removed < s.block_count());
    // Extreme y_max values do not overflow.
    let a = run(&s, Config { y_max: Some(i32::MAX), ..Config::default() });
    assert_eq!(a.removed, run(&s, Config::default()).removed);
    let a = run(&s, Config { y_max: Some(i32::MIN), ground: Ground::At(i32::MAX), ..Config::default() });
    assert_eq!(a.removed, 0, "everything is above y_max");
}
