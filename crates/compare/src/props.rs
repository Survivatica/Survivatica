//! Rotating and mirroring block-state properties, following vanilla's
//! `BlockState::rotate` / `BlockState::mirror`, but derived from the same 2×2
//! matrix as positions so states and positions can never disagree.

use litestudio_schematic::BlockState;

use crate::transform::{Mirror, Rotation, Transform};

/// Horizontal directions as (x, z) unit vectors.
const HORIZONTAL: [(&str, (i32, i32)); 4] =
    [("north", (0, -1)), ("east", (1, 0)), ("south", (0, 1)), ("west", (-1, 0))];

/// Map a direction name ("north", "up"...) through the orientation.
fn map_dir(t: &Transform, dir: &str) -> Option<&'static str> {
    match dir {
        "up" => Some("up"),
        "down" => Some("down"),
        _ => {
            let (_, (x, z)) = HORIZONTAL.iter().find(|(n, _)| *n == dir)?;
            let p = t.orient_pos(glam::IVec3::new(*x, 0, *z));
            HORIZONTAL.iter().find(|(_, v)| *v == (p.x, p.z)).map(|(n, _)| *n)
        }
    }
}

fn swap_left_right(v: &str) -> String {
    if let Some(rest) = v.strip_suffix("left") {
        format!("{rest}right")
    } else if let Some(rest) = v.strip_suffix("right") {
        format!("{rest}left")
    } else {
        v.to_owned()
    }
}

/// Rail `shape` values: straight, ascending and curved.
fn map_rail_shape(t: &Transform, v: &str) -> Option<String> {
    if let Some(d) = v.strip_prefix("ascending_") {
        return Some(format!("ascending_{}", map_dir(t, d)?));
    }
    let (a, b) = v.split_once('_')?;
    let (a, b) = (map_dir(t, a)?, map_dir(t, b)?);
    let is_ns = |d: &str| d == "north" || d == "south";
    Some(match (is_ns(a), is_ns(b)) {
        (true, true) => "north_south".to_owned(),
        (false, false) => "east_west".to_owned(),
        // Curves are spelled north/south first, then east/west.
        (true, false) => format!("{a}_{b}"),
        (false, true) => format!("{b}_{a}"),
    })
}

/// 16-step rotation (signs, banners, heads): 0 = south, 4 = west, 8 = north, 12 = east.
fn map_rotation16(rotation: Rotation, mirror: Mirror, r: u8) -> u8 {
    let r = r % 16;
    let mirrored = match mirror {
        Mirror::None => r,
        Mirror::X => (16 - r) % 16,
        Mirror::Z => (24 - r) % 16,
    };
    (mirrored + 4 * rotation.quarter_turns()) % 16
}

pub(crate) fn transform_state(state: &BlockState, rotation: Rotation, mirror: Mirror) -> BlockState {
    if rotation == Rotation::R0 && mirror == Mirror::None {
        return state.clone();
    }
    let t = Transform { rotation, mirror, offset: glam::IVec3::ZERO };
    let odd = rotation.quarter_turns() % 2 == 1;
    let mirrored = mirror != Mirror::None;
    let name = state.name();
    let is_rail = name.ends_with("rail");
    let props: Vec<(String, String)> = state
        .properties()
        .map(|(k, v)| {
            let value = match k {
                "facing" => map_dir(&t, v).map(str::to_owned),
                "axis" if odd => Some(match v {
                    "x" => "z".to_owned(),
                    "z" => "x".to_owned(),
                    other => other.to_owned(),
                }),
                "rotation" => v.parse::<u8>().ok().map(|r| map_rotation16(rotation, mirror, r).to_string()),
                "shape" if is_rail => map_rail_shape(&t, v),
                "shape" if mirrored && (v.ends_with("left") || v.ends_with("right")) => Some(swap_left_right(v)),
                "hinge" | "type" if mirrored && (v == "left" || v == "right") => Some(swap_left_right(v)),
                // Jigsaw / crafter: "<front>_<top>".
                "orientation" => {
                    v.split_once('_').and_then(|(a, b)| Some(format!("{}_{}", map_dir(&t, a)?, map_dir(&t, b)?)))
                }
                _ => None,
            };
            // Connection-style keys (fences, walls, panes, redstone, vines...): the key moves.
            let key = map_dir(&t, k).filter(|_| HORIZONTAL.iter().any(|(n, _)| *n == k)).unwrap_or(k);
            (key.to_owned(), value.unwrap_or_else(|| v.to_owned()))
        })
        .collect();
    BlockState::new(state.id(), props)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(id: &str, props: &[(&str, &str)]) -> BlockState {
        BlockState::new(id, props.iter().copied())
    }

    fn apply(r: Rotation, m: Mirror, s: &BlockState) -> BlockState {
        transform_state(s, r, m)
    }

    #[test]
    fn facing_rotates_clockwise() {
        let s = st("oak_stairs", &[("facing", "north"), ("half", "bottom"), ("shape", "straight")]);
        assert_eq!(apply(Rotation::R90, Mirror::None, &s).prop("facing"), Some("east"));
        assert_eq!(apply(Rotation::R180, Mirror::None, &s).prop("facing"), Some("south"));
        assert_eq!(apply(Rotation::R270, Mirror::None, &s).prop("facing"), Some("west"));
        let up = st("piston", &[("facing", "up")]);
        assert_eq!(apply(Rotation::R90, Mirror::X, &up), up);
    }

    #[test]
    fn stairs_shape_swaps_only_on_mirror() {
        let s = st("oak_stairs", &[("facing", "east"), ("shape", "inner_left")]);
        assert_eq!(apply(Rotation::R90, Mirror::None, &s).prop("shape"), Some("inner_left"));
        let m = apply(Rotation::R0, Mirror::X, &s);
        assert_eq!((m.prop("facing"), m.prop("shape")), (Some("west"), Some("inner_right")));
        let m = apply(Rotation::R0, Mirror::Z, &st("oak_stairs", &[("facing", "east"), ("shape", "outer_right")]));
        assert_eq!((m.prop("facing"), m.prop("shape")), (Some("east"), Some("outer_left")));
    }

    #[test]
    fn rails() {
        let r = |v: &str, rot| apply(rot, Mirror::None, &st("rail", &[("shape", v)])).prop("shape").unwrap().to_owned();
        assert_eq!(r("north_south", Rotation::R90), "east_west");
        assert_eq!(r("ascending_north", Rotation::R90), "ascending_east");
        assert_eq!(r("north_east", Rotation::R90), "south_east");
        assert_eq!(r("south_west", Rotation::R90), "north_west");
        let m = apply(Rotation::R0, Mirror::X, &st("rail", &[("shape", "north_east")]));
        assert_eq!(m.prop("shape"), Some("north_west"));
    }

    #[test]
    fn connections_move_with_the_block() {
        let f = st("oak_fence", &[("north", "true"), ("east", "false"), ("south", "false"), ("west", "false")]);
        let r = apply(Rotation::R90, Mirror::None, &f);
        assert_eq!((r.prop("east"), r.prop("north")), (Some("true"), Some("false")));
        let w = st("cobblestone_wall", &[("north", "tall"), ("east", "low"), ("up", "true")]);
        let m = apply(Rotation::R0, Mirror::X, &w);
        assert_eq!((m.prop("north"), m.prop("west"), m.prop("up")), (Some("tall"), Some("low"), Some("true")));
    }

    #[test]
    fn sign_rotation_sixteen_steps() {
        for r in 0..16u8 {
            let s = st("oak_sign", &[("rotation", &r.to_string())]);
            let turned = apply(Rotation::R90, Mirror::None, &s);
            assert_eq!(turned.prop("rotation").unwrap().parse::<u8>().unwrap(), (r + 4) % 16);
        }
        // South (0) and north (8) are fixed by an east-west flip; west (4) <-> east (12).
        let m = |r: &str, mi| {
            apply(Rotation::R0, mi, &st("oak_sign", &[("rotation", r)])).prop("rotation").unwrap().to_owned()
        };
        assert_eq!(m("0", Mirror::X), "0");
        assert_eq!(m("4", Mirror::X), "12");
        assert_eq!(m("0", Mirror::Z), "8");
        assert_eq!(m("4", Mirror::Z), "4");
    }

    #[test]
    fn doors_and_chests_flip_handedness() {
        let d = st("oak_door", &[("facing", "north"), ("hinge", "left"), ("half", "lower")]);
        let m = apply(Rotation::R0, Mirror::X, &d);
        assert_eq!((m.prop("facing"), m.prop("hinge")), (Some("north"), Some("right")));
        let c = st("chest", &[("facing", "south"), ("type", "left")]);
        assert_eq!(apply(Rotation::R0, Mirror::Z, &c).prop("type"), Some("right"));
        let slab = st("oak_slab", &[("type", "top")]);
        assert_eq!(apply(Rotation::R0, Mirror::Z, &slab), slab);
    }

    #[test]
    fn axis_swaps_on_quarter_turns() {
        let log = st("oak_log", &[("axis", "x")]);
        assert_eq!(apply(Rotation::R90, Mirror::None, &log).prop("axis"), Some("z"));
        assert_eq!(apply(Rotation::R180, Mirror::X, &log).prop("axis"), Some("x"));
    }

    fn samples() -> Vec<BlockState> {
        vec![
            st("oak_stairs", &[("facing", "north"), ("half", "top"), ("shape", "outer_left")]),
            st("rail", &[("shape", "ascending_west")]),
            st("powered_rail", &[("shape", "north_south"), ("powered", "true")]),
            st("rail", &[("shape", "south_east")]),
            st("oak_fence", &[("north", "true"), ("east", "true"), ("south", "false"), ("west", "false")]),
            st(
                "redstone_wire",
                &[("north", "side"), ("east", "up"), ("south", "none"), ("west", "side"), ("power", "3")],
            ),
            st("oak_sign", &[("rotation", "5")]),
            st("oak_door", &[("facing", "east"), ("hinge", "right")]),
            st("chest", &[("facing", "west"), ("type", "right")]),
            st("oak_log", &[("axis", "z")]),
            st("jigsaw", &[("orientation", "north_up")]),
            st("vine", &[("north", "true"), ("up", "true")]),
        ]
    }

    #[test]
    fn four_quarter_turns_and_double_mirrors_are_identity() {
        for s in samples() {
            let mut r = s.clone();
            for _ in 0..4 {
                r = apply(Rotation::R90, Mirror::None, &r);
            }
            assert_eq!(r, s, "R90^4");
            for m in [Mirror::X, Mirror::Z] {
                assert_eq!(apply(Rotation::R0, m, &apply(Rotation::R0, m, &s)), s, "{m:?} twice");
            }
        }
    }

    #[test]
    fn inverse_transform_undoes_states() {
        for s in samples() {
            for (r, m) in Transform::orientations() {
                let t = Transform::new(r, m, glam::IVec3::ZERO);
                assert_eq!(t.inverse().apply_state(&t.apply_state(&s)), s, "{t:?} {s}");
            }
        }
    }
}
