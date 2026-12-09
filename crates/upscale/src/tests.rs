use std::collections::{HashSet, VecDeque};

use litestudio_schematic::{Metadata, Region, UVec3};

use super::*;
use geometry::is_simple;

fn st(id: &str, props: &[(&str, &str)]) -> BlockState {
    BlockState::new(&format!("minecraft:{id}"), props.iter().copied())
}

fn build(n: [i32; 3], f: impl Fn(i32, i32, i32) -> Option<BlockState>) -> Litematic {
    let mut r = Region::new("test", IVec3::ZERO, UVec3::new(n[0] as u32, n[1] as u32, n[2] as u32));
    for y in 0..n[1] {
        for z in 0..n[2] {
            for x in 0..n[0] {
                if let Some(s) = f(x, y, z) {
                    let pi = match r.palette.iter().position(|b| *b == s) {
                        Some(i) => i,
                        None => {
                            r.palette.push(s);
                            r.palette.len() - 1
                        }
                    };
                    let i = r.index(UVec3::new(x as u32, y as u32, z as u32));
                    r.blocks[i] = pi as u32;
                }
            }
        }
    }
    Litematic { version: 6, sub_version: None, data_version: 4440, metadata: Metadata::default(), regions: vec![r] }
}

/// Output blocks by position, relative to the output min corner.
struct Grid {
    n: IVec3,
    blocks: Vec<BlockState>,
}

impl Grid {
    fn of(out: &Output) -> Self {
        let r = &out.litematic.regions[0];
        let d = r.dims();
        let blocks = r.blocks.iter().map(|&i| r.palette[i as usize].clone()).collect();
        Self { n: IVec3::new(d.x as i32, d.y as i32, d.z as i32), blocks }
    }

    fn at(&self, x: i32, y: i32, z: i32) -> &BlockState {
        static AIR: std::sync::OnceLock<BlockState> = std::sync::OnceLock::new();
        if x < 0 || y < 0 || z < 0 || x >= self.n.x || y >= self.n.y || z >= self.n.z {
            return AIR.get_or_init(BlockState::air);
        }
        &self.blocks[((y * self.n.z + z) * self.n.x + x) as usize]
    }

    fn solid(&self, p: IVec3) -> bool {
        let s = self.at(p.x, p.y, p.z);
        matches!(classify(s, BlockCatalog::embedded()).cat, Cat::Solid | Cat::Line)
    }

    /// Air reachable from `start` through faces, staying inside the grid.
    fn reach(&self, start: IVec3) -> HashSet<IVec3> {
        let mut seen = HashSet::from([start]);
        let mut q = VecDeque::from([start]);
        while let Some(p) = q.pop_front() {
            for d in [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
                let n = p + d;
                if n.cmpge(IVec3::ZERO).all() && n.cmplt(self.n).all() && !self.solid(n) && seen.insert(n) {
                    q.push_back(n);
                }
            }
        }
        seen
    }
}

fn run(lit: &Litematic, hollow: bool) -> (Output, Grid) {
    let out = smart_x2(lit, &Options { hollow }).unwrap();
    assert_eq!(out.report.uncovered_octants, 0, "every kept octant is covered");
    let g = Grid::of(&out);
    (out, g)
}

fn nb(solid: impl Fn(i32, i32, i32) -> bool) -> u32 {
    let mut v = 0u32;
    let mut i = 0;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                if (dx, dy, dz) == (0, 0, 0) || solid(dx, dy, dz) {
                    v |= 1 << i;
                }
                i += 1;
            }
        }
    }
    v
}

#[test]
fn simple_points() {
    // Two slabs touching along an edge: the centre is one side of the edge.
    assert!(!is_simple(nb(|x, y, _| (x == -1 && y >= 0) || (x == 0 && y == 1) || (x == 1 && y == -1))));
    assert!(!is_simple(nb(|_, y, _| y == 0)), "inside a plate");
    assert!(is_simple(nb(|x, y, _| y == 0 && x <= 0)), "on the free edge of a plate");
    assert!(is_simple(nb(|_, y, _| y == -1)), "a bump on a plate");
}

#[test]
fn a_one_block_wall_stays_one_block_thick() {
    // A wall standing on a floor (the floor sets the bounds).
    let lit = build([5, 5, 5], |_, y, z| (y == 0 || z == 2).then(|| st("stone", &[])));
    let (out, g) = run(&lit, false);
    assert_eq!(out.report.output_size, IVec3::new(9, 9, 9));
    for y in 2..9 {
        for x in 0..9 {
            let thick: Vec<i32> = (0..9).filter(|&z| !g.at(x, y, z).is_air()).collect();
            assert_eq!(thick, vec![4], "column {x},{y}");
        }
    }
}

#[test]
fn a_two_block_wall_becomes_three_thick() {
    let lit = build([4, 4, 4], |_, _, z| (z == 1 || z == 2).then(|| st("stone", &[])));
    let (_, g) = run(&lit, false);
    for y in 0..7 {
        for x in 0..7 {
            let thick: Vec<i32> = (0..7).filter(|&z| !g.at(x, y, z).is_air()).collect();
            assert_eq!(thick, vec![0, 1, 2], "bounds start at the wall");
        }
    }
}

#[test]
fn a_closed_room_stays_closed_with_thin_walls() {
    let lit = build([7, 7, 7], |x, y, z| [x, y, z].iter().any(|&v| v == 0 || v == 6).then(|| st("stone_bricks", &[])));
    let (out, g) = run(&lit, false);
    let inside = g.reach(IVec3::splat(6));
    assert!(!inside.contains(&IVec3::new(0, 6, 6)) && inside.len() == 11 * 11 * 11, "the room is sealed");
    assert!(g.solid(IVec3::new(0, 6, 6)) && !g.solid(IVec3::new(1, 6, 6)), "walls are one block");
    assert_eq!(out.report.output_blocks, 13 * 13 * 13 - 11 * 11 * 11);
}

#[test]
fn a_diagonal_wall_stays_sealed() {
    // Blocks touching only along their vertical edges.
    let n = 6;
    let lit = build([n, 3, n], |x, _, z| (x == z).then(|| st("deepslate_bricks", &[])));
    let (_, g) = run(&lit, false);
    let side = g.reach(IVec3::new(10, 2, 0));
    assert!(!side.contains(&IVec3::new(0, 2, 10)), "no way through the diagonal wall");
}

#[test]
fn a_stepped_slab_ceiling_stays_sealed() {
    // Top slabs next to bottom slabs one level lower, all along z: they only
    // touch along an edge. Seen from below nothing must show through.
    let lit = build([6, 3, 6], |x, y, _| match (x < 3, y) {
        (true, 1) => Some(st("nether_brick_slab", &[("type", "top")])),
        (false, 1) => Some(st("nether_brick_slab", &[("type", "bottom")])),
        _ => None,
    });
    let (_, g) = run(&lit, false);
    let below = g.reach(IVec3::new(5, 0, 5));
    assert!(!below.contains(&IVec3::new(5, 4, 5)), "the step riser is closed");
}

#[test]
fn a_slab_floor_stays_a_continuous_slab() {
    let lit = build([5, 2, 5], |_, y, _| (y == 0).then(|| st("oak_slab", &[("type", "bottom")])));
    let (_, g) = run(&lit, false);
    for z in 0..9 {
        for x in 0..9 {
            assert_eq!(g.at(x, 0, z).prop("type"), Some("bottom"), "{x},{z}");
            assert!(g.at(x, 1, z).is_air());
        }
    }
}

#[test]
fn glass_keeps_the_light_behind_it() {
    let lit = build([4, 4, 4], |_, _, z| match z {
        1 => Some(st("yellow_stained_glass", &[])),
        2 => Some(st("glowstone", &[])),
        _ => None,
    });
    let (_, g) = run(&lit, false);
    for y in 0..7 {
        for x in 0..7 {
            assert_eq!(g.at(x, y, 0).name(), "yellow_stained_glass");
            assert_eq!(g.at(x, y, 1).name(), "glowstone", "light right behind the glass at {x},{y}");
        }
    }
}

#[test]
fn fences_reach_the_wall() {
    let lit = build([5, 3, 1], |x, y, _| match (x, y) {
        (0 | 4, _) => Some(st("stone", &[])),
        (_, 1) => Some(st("oak_fence", &[])),
        _ => None,
    });
    let (_, g) = run(&lit, false);
    for x in 1..8 {
        let f = g.at(x, 2, 0);
        assert_eq!(f.name(), "oak_fence", "no gap at {x}");
        assert_eq!((f.prop("east"), f.prop("west")), (Some("true"), Some("true")));
    }
}

fn symmetric_ok(n: i32) {
    // A mirror-symmetric build with steps, slabs and a diagonal.
    let lit = build([n, 4, n], |x, y, z| {
        let mx = x.min(n - 1 - x);
        match y {
            0 => Some(st("stone", &[])),
            1 if mx == z || mx == 0 => Some(st("stone_bricks", &[])),
            2 if mx == 1 => Some(st("stone_slab", &[("type", "bottom")])),
            _ => None,
        }
    });
    let (out, g) = run(&lit, false);
    let w = out.report.output_size.x;
    assert_eq!(w, 2 * n - 1);
    for y in 0..g.n.y {
        for z in 0..g.n.z {
            for x in 0..w {
                let (a, b) = (g.at(x, y, z), g.at(w - 1 - x, y, z));
                fn mirrored(f: Option<&str>) -> Option<&str> {
                    match f {
                        Some("east") => Some("west"),
                        Some("west") => Some("east"),
                        o => o,
                    }
                }
                assert_eq!(
                    (a.name(), a.prop("type"), a.prop("half"), mirrored(a.prop("facing"))),
                    (b.name(), b.prop("type"), b.prop("half"), b.prop("facing")),
                    "mirror at {x},{y},{z} (n = {n})"
                );
            }
        }
    }
}

#[test]
fn odd_and_even_builds_stay_symmetric() {
    symmetric_ok(7);
    symmetric_ok(6);
}

#[test]
fn a_one_block_spire_stays_one_block() {
    let lit = build([5, 6, 5], |x, y, z| (y == 0 || (x == 2 && z == 2)).then(|| st("stone", &[])));
    let (_, g) = run(&lit, false);
    for y in 2..11 {
        let row: Vec<(i32, i32)> =
            (0..9).flat_map(|z| (0..9).map(move |x| (x, z))).filter(|&(x, z)| !g.at(x, y, z).is_air()).collect();
        assert_eq!(row, vec![(4, 4)], "level {y}");
    }
}

#[test]
fn stairs_keep_their_shape_and_seams() {
    // A flight of stairs alone: each step touches the next along an edge.
    let lit = build([5, 5, 2], |x, y, _| {
        (y == x).then(|| st("stone_brick_stairs", &[("facing", "east"), ("half", "bottom"), ("shape", "straight")]))
    });
    let (_, g) = run(&lit, false);
    assert_eq!(g.at(4, 4, 0).name(), "stone_brick_stairs");
    assert_eq!(g.at(4, 4, 0).prop("facing"), Some("east"));
    // The air above the stairs does not reach under them.
    let above = g.reach(IVec3::new(0, 8, 0));
    assert!(!above.contains(&IVec3::new(8, 0, 0)));
}

#[test]
fn small_blocks_stay_on_their_support() {
    let lit = build([3, 3, 3], |x, y, z| match (x, y, z) {
        (0, _, _) => Some(st("stone", &[])),
        (1, 1, 1) => Some(st("wall_torch", &[("facing", "east")])),
        (2, 0, _) => Some(st("stone", &[])),
        (2, 1, 1) => Some(st("poppy", &[])),
        _ => None,
    });
    let (_, g) = run(&lit, false);
    let torch = (0..5).flat_map(|x| (0..5).map(move |y| (x, y))).find(|&(x, y)| g.at(x, y, 2).name() == "wall_torch");
    let (tx, ty) = torch.expect("torch placed");
    assert!(g.solid(IVec3::new(tx - 1, ty, 2)), "torch against the wall");
    let poppy = (0..5).find(|&y| g.at(4, y, 2).name() == "poppy").expect("poppy placed");
    assert!(g.solid(IVec3::new(4, poppy - 1, 2)), "poppy on the ground");
}

#[test]
fn doors_keep_both_halves_together() {
    let lit = build([3, 4, 3], |_, y, z| match (y, z) {
        (0, _) => Some(st("stone", &[])),
        (1, 1) => Some(st("oak_door", &[("half", "lower"), ("facing", "north")])),
        (2, 1) => Some(st("oak_door", &[("half", "upper"), ("facing", "north")])),
        _ => None,
    });
    let (out, g) = run(&lit, false);
    assert_eq!(out.report.two_part_blocks, 3);
    for x in [0, 2, 4] {
        let low = (0..7).find(|&y| g.at(x, y, 2).prop("half") == Some("lower")).expect("lower half");
        assert_eq!(g.at(x, low + 1, 2).prop("half"), Some("upper"));
        assert!(g.solid(IVec3::new(x, low - 1, 2)), "door on the floor");
    }
}

#[test]
fn water_fills_the_doubled_volume() {
    let lit = build([3, 2, 3], |_, y, _| match y {
        0 => Some(st("stone", &[])),
        _ => Some(st("water", &[("level", "0")])),
    });
    let (_, g) = run(&lit, false);
    for z in 0..5 {
        for x in 0..5 {
            assert_eq!(g.at(x, 2, z).name(), "water");
        }
    }
}

#[test]
fn hollow_removes_only_buried_blocks() {
    let lit = build([5, 5, 5], |_, _, _| Some(st("stone", &[])));
    let (full, _) = run(&lit, false);
    let (out, g) = run(&lit, true);
    assert_eq!(full.report.output_blocks, 9 * 9 * 9);
    assert_eq!(out.report.output_blocks, 9 * 9 * 9 - 7 * 7 * 7);
    assert!(g.at(4, 4, 4).is_air() && g.at(1, 4, 4).is_air() && !g.at(0, 4, 4).is_air());
}

#[test]
fn beacons_keep_their_base() {
    let lit = build([3, 2, 3], |x, y, z| match y {
        0 => Some(st("iron_block", &[])),
        _ => (x == 1 && z == 1).then(|| st("beacon", &[])),
    });
    let (_, g) = run(&lit, false);
    assert_eq!(g.at(2, 2, 2).name(), "beacon");
    for dz in -1..=1 {
        for dx in -1..=1 {
            assert_eq!(g.at(2 + dx, 1, 2 + dz).name(), "iron_block");
        }
    }
}
