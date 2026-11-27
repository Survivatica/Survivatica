//! Approximate block geometry from block ids and properties.
//!
//! Boxes are in 1/16 block units, `min` inclusive, `max` exclusive, all within
//! `0..=16`. Shapes are defined for `facing=north` and rotated as needed.

use litestudio_schematic::BlockState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Box16 {
    pub min: [u8; 3],
    pub max: [u8; 3],
}

const fn b(x0: u8, y0: u8, z0: u8, x1: u8, y1: u8, z1: u8) -> Box16 {
    Box16 { min: [x0, y0, z0], max: [x1, y1, z1] }
}

impl Box16 {
    /// Rotate around the vertical axis by `quarter_turns` clockwise (seen from above).
    fn rotate_y(self, quarter_turns: u8) -> Self {
        let mut r = self;
        for _ in 0..quarter_turns % 4 {
            // (dx, dz) -> (-dz, dx) around the block centre (8, 8)
            let (x0, x1, z0, z1) = (r.min[0], r.max[0], r.min[2], r.max[2]);
            r.min[0] = 16 - z1;
            r.max[0] = 16 - z0;
            r.min[2] = x0;
            r.max[2] = x1;
        }
        r
    }

    fn flip_y(self) -> Self {
        Self { min: [self.min[0], 16 - self.max[1], self.min[2]], max: [self.max[0], 16 - self.min[1], self.max[2]] }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// Full cube: hides neighbours, greedy-meshed.
    Full,
    /// Union of boxes.
    Boxes(Vec<Box16>),
    /// Two crossed double-sided quads (plants), `height` in 1/16.
    Cross { height: u8 },
}

fn turns(facing: Option<&str>) -> u8 {
    match facing {
        Some("east") => 1,
        Some("south") => 2,
        Some("west") => 3,
        _ => 0,
    }
}

fn rotated(boxes: &[Box16], facing: Option<&str>) -> Shape {
    let t = turns(facing);
    Shape::Boxes(boxes.iter().map(|b| b.rotate_y(t)).collect())
}

fn is_true(s: &BlockState, k: &str) -> bool {
    matches!(s.prop(k), Some("true") | Some("low") | Some("tall") | Some("side") | Some("up"))
}

/// Arms of fences / panes / walls towards connected sides.
fn arms(s: &BlockState, w0: u8, w1: u8, y0: u8, y1: u8) -> Vec<Box16> {
    let mut v = Vec::new();
    if is_true(s, "north") {
        v.push(b(w0, y0, 0, w1, y1, 8));
    }
    if is_true(s, "south") {
        v.push(b(w0, y0, 8, w1, y1, 16));
    }
    if is_true(s, "west") {
        v.push(b(0, y0, w0, 8, y1, w1));
    }
    if is_true(s, "east") {
        v.push(b(8, y0, w0, 16, y1, w1));
    }
    v
}

const CROSS_EXACT: &[&str] = &[
    "short_grass",
    "grass",
    "tall_grass",
    "fern",
    "large_fern",
    "dead_bush",
    "dandelion",
    "poppy",
    "blue_orchid",
    "allium",
    "azure_bluet",
    "oxeye_daisy",
    "cornflower",
    "lily_of_the_valley",
    "wither_rose",
    "torchflower",
    "sunflower",
    "lilac",
    "rose_bush",
    "peony",
    "pitcher_plant",
    "open_eyeblossom",
    "closed_eyeblossom",
    "sugar_cane",
    "kelp",
    "kelp_plant",
    "seagrass",
    "tall_seagrass",
    "wheat",
    "carrots",
    "potatoes",
    "beetroots",
    "torchflower_crop",
    "pitcher_crop",
    "sweet_berry_bush",
    "cobweb",
    "hanging_roots",
    "twisting_vines",
    "twisting_vines_plant",
    "weeping_vines",
    "weeping_vines_plant",
    "cave_vines",
    "cave_vines_plant",
    "nether_sprouts",
    "warped_roots",
    "crimson_roots",
    "nether_wart",
    "bush",
    "firefly_bush",
    "short_dry_grass",
    "tall_dry_grass",
    "cactus_flower",
    "melon_stem",
    "pumpkin_stem",
    "attached_melon_stem",
    "attached_pumpkin_stem",
    "small_dripleaf",
    "spore_blossom",
    "mangrove_propagule",
    "bamboo_sapling",
    "red_mushroom",
    "brown_mushroom",
    "crimson_fungus",
    "warped_fungus",
    "glow_berries",
];

fn is_cross(name: &str) -> bool {
    CROSS_EXACT.contains(&name)
        || name.ends_with("_sapling")
        || name.ends_with("_tulip")
        || (name.ends_with("_coral") && !name.ends_with("_block"))
        || name.ends_with("_coral_fan")
}

pub fn shape_of(s: &BlockState) -> Shape {
    let name = s.name();
    let facing = s.prop("facing");

    if is_cross(name) {
        let height = match name {
            "wheat" | "carrots" | "potatoes" | "beetroots" => 12,
            "short_grass" | "grass" | "fern" | "nether_sprouts" | "short_dry_grass" => 13,
            "red_mushroom" | "brown_mushroom" | "crimson_fungus" | "warped_fungus" => 9,
            _ => 16,
        };
        return Shape::Cross { height };
    }
    if name.ends_with("_coral_wall_fan") {
        return Shape::Cross { height: 10 };
    }

    // Slabs and stairs.
    if name.ends_with("_slab") {
        return match s.prop("type") {
            Some("double") => Shape::Full,
            Some("top") => Shape::Boxes(vec![b(0, 8, 0, 16, 16, 16)]),
            _ => Shape::Boxes(vec![b(0, 0, 0, 16, 8, 16)]),
        };
    }
    if name.ends_with("_stairs") {
        let mut boxes = vec![b(0, 0, 0, 16, 8, 16), b(0, 8, 0, 16, 16, 8)];
        if s.prop("half") == Some("top") {
            boxes = boxes.into_iter().map(Box16::flip_y).collect();
        }
        return rotated(&boxes, facing);
    }

    // Thin floor things.
    if name.ends_with("_carpet") || name == "moss_carpet" || name == "pale_moss_carpet" {
        return Shape::Boxes(vec![b(0, 0, 0, 16, 1, 16)]);
    }
    if name.ends_with("rail")
        || matches!(name, "redstone_wire" | "tripwire" | "lily_pad" | "pink_petals" | "wildflowers" | "leaf_litter")
    {
        return Shape::Boxes(vec![b(0, 0, 0, 16, 1, 16)]);
    }
    if name.ends_with("_pressure_plate") {
        return Shape::Boxes(vec![b(1, 0, 1, 15, 1, 15)]);
    }
    if name == "snow" {
        let layers: u8 = s.prop("layers").and_then(|v| v.parse().ok()).unwrap_or(1);
        return if layers >= 8 { Shape::Full } else { Shape::Boxes(vec![b(0, 0, 0, 16, layers * 2, 16)]) };
    }
    if matches!(name, "farmland" | "dirt_path") {
        return Shape::Boxes(vec![b(0, 0, 0, 16, 15, 16)]);
    }

    // Connected thin blocks.
    if name.ends_with("_fence") {
        let mut v = vec![b(6, 0, 6, 10, 16, 10)];
        v.extend(arms(s, 7, 9, 6, 9));
        v.extend(arms(s, 7, 9, 12, 15));
        return Shape::Boxes(v);
    }
    if name.ends_with("_fence_gate") {
        let closed = [b(0, 5, 7, 16, 16, 9)];
        let t = if matches!(facing, Some("east") | Some("west")) { 1 } else { 0 };
        return Shape::Boxes(closed.iter().map(|x| x.rotate_y(t)).collect());
    }
    if name.ends_with("_wall") && !name.contains("_wall_") {
        let mut v = vec![b(4, 0, 4, 12, 16, 12)];
        v.extend(arms(s, 5, 11, 0, 14));
        return Shape::Boxes(v);
    }
    if name.ends_with("_pane") || name == "iron_bars" {
        let mut v = vec![b(7, 0, 7, 9, 16, 9)];
        v.extend(arms(s, 7, 9, 0, 16));
        return Shape::Boxes(v);
    }

    // Doors, trapdoors, ladders, signs.
    if name.ends_with("_door") {
        let open = s.prop("open") == Some("true");
        let t = turns(facing) + if open { if s.prop("hinge") == Some("right") { 3 } else { 1 } } else { 0 };
        return Shape::Boxes(vec![b(0, 0, 13, 16, 16, 16).rotate_y(t)]);
    }
    if name.ends_with("_trapdoor") {
        if s.prop("open") == Some("true") {
            return rotated(&[b(0, 0, 13, 16, 16, 16)], facing);
        }
        return Shape::Boxes(vec![if s.prop("half") == Some("top") {
            b(0, 13, 0, 16, 16, 16)
        } else {
            b(0, 0, 0, 16, 3, 16)
        }]);
    }
    if name == "ladder" {
        return rotated(&[b(0, 0, 13, 16, 16, 16)], facing);
    }
    if name.ends_with("_wall_sign") {
        return rotated(&[b(0, 4, 14, 16, 12, 16)], facing);
    }
    if name.ends_with("_wall_hanging_sign") {
        return rotated(&[b(1, 0, 7, 15, 10, 9)], facing);
    }
    if name.ends_with("_hanging_sign") {
        return Shape::Boxes(vec![b(1, 0, 7, 15, 10, 9)]);
    }
    if name.ends_with("_sign") {
        return Shape::Boxes(vec![b(7, 0, 7, 9, 9, 9), b(0, 9, 7, 16, 16, 9)]);
    }
    if name.ends_with("_wall_banner") {
        return rotated(&[b(1, 0, 14, 15, 14, 16)], facing);
    }
    if name.ends_with("_banner") {
        return Shape::Boxes(vec![b(7, 0, 7, 9, 16, 9), b(1, 4, 7, 15, 16, 8)]);
    }

    // Small things.
    if matches!(name, "torch" | "soul_torch" | "redstone_torch" | "copper_torch") {
        return Shape::Boxes(vec![b(7, 0, 7, 9, 10, 9)]);
    }
    if name.ends_with("wall_torch") {
        return rotated(&[b(7, 3, 11, 9, 13, 16)], facing);
    }
    if name.ends_with("lantern") && name != "sea_lantern" && name != "jack_o_lantern" {
        return Shape::Boxes(vec![if s.prop("hanging") == Some("true") {
            b(5, 1, 5, 11, 10, 11)
        } else {
            b(5, 0, 5, 11, 9, 11)
        }]);
    }
    if matches!(name, "chain" | "iron_chain" | "end_rod" | "lightning_rod") || name.ends_with("_chain") {
        return Shape::Boxes(vec![match s.prop("axis").or(facing) {
            Some("x") | Some("east") | Some("west") => b(0, 7, 7, 16, 9, 9),
            Some("z") | Some("north") | Some("south") => b(7, 7, 0, 9, 9, 16),
            _ => b(7, 0, 7, 9, 16, 9),
        }]);
    }
    if name.ends_with("_button") {
        return Shape::Boxes(vec![b(5, 0, 6, 11, 2, 10)]);
    }
    if name == "lever" {
        return Shape::Boxes(vec![b(5, 0, 4, 11, 3, 12)]);
    }
    if name == "flower_pot" || name.starts_with("potted_") {
        return Shape::Boxes(vec![b(5, 0, 5, 11, 6, 11)]);
    }
    if name.ends_with("candle") {
        return Shape::Boxes(vec![b(6, 0, 6, 10, 7, 10)]);
    }
    if name == "sea_pickle" || name == "turtle_egg" {
        return Shape::Boxes(vec![b(5, 0, 5, 11, 6, 11)]);
    }
    if (name.ends_with("_head") || name.ends_with("_skull")) && !name.contains("_wall_") {
        return Shape::Boxes(vec![b(4, 0, 4, 12, 8, 12)]);
    }
    if name.ends_with("_wall_head") || name.ends_with("_wall_skull") {
        return rotated(&[b(4, 4, 8, 12, 12, 16)], facing);
    }
    if name == "vine" || name == "glow_lichen" || name == "sculk_vein" || name == "resin_clump" {
        let mut v = Vec::new();
        for (k, bx) in [
            ("north", b(0, 0, 0, 16, 16, 1)),
            ("south", b(0, 0, 15, 16, 16, 16)),
            ("west", b(0, 0, 0, 1, 16, 16)),
            ("east", b(15, 0, 0, 16, 16, 16)),
            ("up", b(0, 15, 0, 16, 16, 16)),
            ("down", b(0, 0, 0, 16, 1, 16)),
        ] {
            if s.prop(k) == Some("true") {
                v.push(bx);
            }
        }
        if v.is_empty() {
            v.push(b(0, 0, 15, 16, 16, 16));
        }
        return Shape::Boxes(v);
    }

    // Shorter-than-full blocks.
    let h = match name {
        "chest" | "trapped_chest" | "ender_chest" => Some((1, 14, 15)),
        "cactus" => Some((1, 16, 15)),
        "enchanting_table" => Some((0, 12, 16)),
        "daylight_detector" => Some((0, 6, 16)),
        "stonecutter" => Some((0, 9, 16)),
        "cake" | "candle_cake" => Some((1, 8, 15)),
        "campfire" | "soul_campfire" => Some((0, 7, 16)),
        "end_portal_frame" => Some((0, 13, 16)),
        "brewing_stand" => Some((7, 14, 9)),
        "bamboo" => Some((6, 16, 10)),
        "conduit" | "heavy_core" => Some((5, 11, 11)),
        "decorated_pot" => Some((1, 16, 15)),
        n if n.ends_with("_bed") => Some((0, 9, 16)),
        n if n.ends_with("candle_cake") => Some((1, 8, 15)),
        n if n.ends_with("comparator") || n.ends_with("repeater") => Some((0, 2, 16)),
        _ => None,
    };
    if let Some((lo, top, hi)) = h {
        return Shape::Boxes(vec![b(lo, 0, lo, hi, top, hi)]);
    }
    Shape::Full
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(id: &str, props: &[(&str, &str)]) -> BlockState {
        BlockState::new(id, props.iter().copied())
    }

    #[test]
    fn rotation_moves_the_north_face_clockwise() {
        let door = b(0, 0, 13, 16, 16, 16);
        assert_eq!(door.rotate_y(1), b(0, 0, 0, 3, 16, 16)); // east
        assert_eq!(door.rotate_y(2), b(0, 0, 0, 16, 16, 3)); // south
        assert_eq!(door.rotate_y(3), b(13, 0, 0, 16, 16, 16)); // west
        assert_eq!(door.rotate_y(4), door);
    }

    #[test]
    fn common_shapes() {
        assert_eq!(shape_of(&st("oak_slab", &[("type", "double")])), Shape::Full);
        assert_eq!(shape_of(&st("oak_slab", &[("type", "top")])), Shape::Boxes(vec![b(0, 8, 0, 16, 16, 16)]));
        assert_eq!(shape_of(&st("stone", &[])), Shape::Full);
        assert!(matches!(shape_of(&st("poppy", &[])), Shape::Cross { .. }));
        assert!(matches!(shape_of(&st("oak_fence", &[("north", "true")])), Shape::Boxes(v) if v.len() == 3));
        assert!(matches!(shape_of(&st("cobblestone_wall", &[])), Shape::Boxes(_)));
        assert_eq!(shape_of(&st("oak_wall_sign", &[("facing", "north")])), Shape::Boxes(vec![b(0, 4, 14, 16, 12, 16)]));
    }
}
