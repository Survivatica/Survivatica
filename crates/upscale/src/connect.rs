//! States that depend on the neighbours, recomputed the way the game does
//! when the blocks are placed by hand: stairs corners, and the arms of
//! fences, panes, bars and walls.

use litestudio_materials::BlockCatalog;
use litestudio_schematic::{BlockState, IVec3};

use crate::blocks::{Cat, FULL, HORIZONTAL, ccw, dir_vec, with_props};
use crate::out::Out;

fn axis_of(d: &str) -> u8 {
    if matches!(d, "east" | "west") { 0 } else { 2 }
}

fn opposite(d: &str) -> &'static str {
    match d {
        "north" => "south",
        "south" => "north",
        "east" => "west",
        _ => "east",
    }
}

fn is_stairs(s: &BlockState) -> bool {
    s.name().ends_with("_stairs")
}

/// Shape the game gives to stairs from their neighbours.
pub fn stairs_shape(out: &Out, p: IVec3) -> &'static str {
    let s = out.state(p);
    let facing = s.prop("facing").unwrap_or("north");
    let half = s.prop("half").unwrap_or("bottom");
    let f = dir_vec(facing).unwrap_or(IVec3::NEG_Z);
    let can_take = |d: &str| {
        let n = out.state(p + dir_vec(d).unwrap_or(IVec3::ZERO));
        !(is_stairs(n) && n.prop("facing") == Some(facing) && n.prop("half") == Some(half))
    };
    let behind = out.state(p + f);
    if is_stairs(behind) && behind.prop("half") == Some(half) {
        let d = behind.prop("facing").unwrap_or("north");
        if axis_of(d) != axis_of(facing) && can_take(opposite(d)) {
            return if d == ccw(facing) { "outer_left" } else { "outer_right" };
        }
    }
    let front = out.state(p - f);
    if is_stairs(front) && front.prop("half") == Some(half) {
        let d = front.prop("facing").unwrap_or("north");
        if axis_of(d) != axis_of(facing) && can_take(d) {
            return if d == ccw(facing) { "inner_left" } else { "inner_right" };
        }
    }
    "straight"
}

/// Recompute every stairs shape; returns the positions of the stairs.
pub fn shape_stairs(out: &mut Out, catalog: &BlockCatalog) -> Vec<IVec3> {
    let stairs: Vec<IVec3> =
        (0..out.cells.len()).filter(|&i| is_stairs(&out.palette[out.cells[i] as usize])).map(|i| out.pos(i)).collect();
    let shapes: Vec<&str> = stairs.iter().map(|&p| stairs_shape(out, p)).collect();
    for (&p, shape) in stairs.iter().zip(shapes) {
        let s = with_props(out.state(p), &[("shape", shape)]);
        out.set(p, &s, catalog);
    }
    stairs
}

/// The face of `s` turned towards `side` is a full square the arms of a
/// fence, pane or wall attach to.
fn sturdy(out: &Out, p: IVec3, side: &str) -> bool {
    let s = out.state(p);
    let info = out.info_at(p);
    if info.cat == Cat::Solid && info.octs == FULL {
        return !s.name().ends_with("_leaves");
    }
    is_stairs(s) && s.prop("facing") == Some(side)
}

fn gate_across(s: &BlockState, d: &str) -> bool {
    s.name().ends_with("_fence_gate") && s.prop("facing").is_some_and(|f| axis_of(f) != axis_of(d))
}

#[derive(PartialEq)]
enum Kind {
    WoodFence,
    NetherFence,
    Pane,
    Wall,
    Gate,
}

fn kind(s: &BlockState) -> Option<Kind> {
    let n = s.name();
    Some(if n == "nether_brick_fence" {
        Kind::NetherFence
    } else if n.ends_with("_fence") {
        Kind::WoodFence
    } else if n.ends_with("_pane") || n == "iron_bars" {
        Kind::Pane
    } else if n.ends_with("_fence_gate") {
        Kind::Gate
    } else if n.ends_with("_wall") && !n.contains("_wall_") {
        Kind::Wall
    } else {
        return None;
    })
}

fn connects(out: &Out, p: IVec3, me: &Kind, d: &str) -> bool {
    let q = p + dir_vec(d).unwrap_or(IVec3::ZERO);
    let n = out.state(q);
    if sturdy(out, q, opposite(d)) {
        return true;
    }
    match (me, kind(n)) {
        (Kind::WoodFence, Some(Kind::WoodFence)) | (Kind::NetherFence, Some(Kind::NetherFence)) => true,
        (Kind::WoodFence | Kind::NetherFence | Kind::Wall, Some(Kind::Gate)) => gate_across(n, d),
        (Kind::Pane | Kind::Wall, Some(Kind::Pane | Kind::Wall)) => true,
        _ => false,
    }
}

/// Recompute the arms of fences, panes, bars and walls.
pub fn connect_lines(out: &mut Out, catalog: &BlockCatalog) {
    let mut updates: Vec<(IVec3, BlockState)> = Vec::new();
    for i in 0..out.cells.len() {
        let s = &out.palette[out.cells[i] as usize];
        let Some(k) = kind(s) else { continue };
        if k == Kind::Gate {
            continue;
        }
        let p = out.pos(i);
        let arms: Vec<bool> = HORIZONTAL.iter().map(|d| connects(out, p, &k, d)).collect();
        let props: Vec<(&str, String)> = if k == Kind::Wall {
            let above = p + IVec3::Y;
            let ab = out.state(above);
            let tall = |d: &str| {
                sturdy(out, above, "down") || (kind(ab) == Some(Kind::Wall) && ab.prop(d).is_some_and(|v| v != "none"))
            };
            let mut v: Vec<(&str, String)> = HORIZONTAL
                .iter()
                .zip(&arms)
                .map(|(d, &a)| {
                    (
                        *d,
                        if !a {
                            "none"
                        } else if tall(d) {
                            "tall"
                        } else {
                            "low"
                        }
                        .to_owned(),
                    )
                })
                .collect();
            let straight = (arms[0] && arms[2] && !arms[1] && !arms[3]) || (arms[1] && arms[3] && !arms[0] && !arms[2]);
            v.push(("up", (!straight).to_string()));
            v
        } else {
            HORIZONTAL.iter().zip(&arms).map(|(d, &a)| (*d, a.to_string())).collect()
        };
        let set: Vec<(&str, &str)> = props.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let ns = with_props(s, &set);
        if &ns != s {
            updates.push((p, ns));
        }
    }
    for (p, s) in updates {
        out.set(p, &s, catalog);
    }
}
