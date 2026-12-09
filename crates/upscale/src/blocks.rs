//! What every block state is for the ×2: its category, the octants
//! (half-blocks) it fills, and its slab / stairs / full variants.
//!
//! Octant bit layout: `bit = x | y << 1 | z << 2`, each coordinate 0 (low
//! half) or 1 (high half) of the block.

use litestudio_materials::BlockCatalog;
use litestudio_mesh::appearance::{Shape, shape_of};
use litestudio_schematic::{BlockState, IVec3};

/// Every octant.
pub const FULL: u8 = 0xFF;
/// Lower half (bottom slab).
pub const LOW: u8 = 0x33;
/// Upper half (top slab).
pub const HIGH: u8 = 0xCC;

/// How a block takes part in the ×2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cat {
    Air,
    /// Takes part in the geometry with its octants (full blocks, slabs,
    /// stairs, glass, leaves, chests...).
    Solid,
    /// Thin connected blocks (fences, gates, walls, panes, bars): one block
    /// wide, but they close a wall like a solid block and stretch to it.
    Line,
    /// Too small to shape the build (torches, flowers, carpets, rails,
    /// signs, buttons...): placed once, against its support.
    Decor,
    /// Made of two parts that must stay together (doors, beds, tall plants).
    Multi,
    /// Water, lava: fills the doubled volume.
    Fluid,
}

#[derive(Debug, Clone, Copy)]
pub struct Info {
    pub cat: Cat,
    /// Octants that count as matter for the geometry.
    pub octs: u8,
    /// Full block that hides what is behind it.
    pub opaque: bool,
}

/// Horizontal or vertical direction of a block property.
pub fn dir_vec(d: &str) -> Option<IVec3> {
    Some(match d {
        "north" => IVec3::new(0, 0, -1),
        "south" => IVec3::new(0, 0, 1),
        "west" => IVec3::new(-1, 0, 0),
        "east" => IVec3::new(1, 0, 0),
        "up" => IVec3::new(0, 1, 0),
        "down" => IVec3::new(0, -1, 0),
        _ => return None,
    })
}

/// Counterclockwise neighbour of a horizontal direction, seen from above.
pub fn ccw(d: &str) -> &'static str {
    match d {
        "north" => "west",
        "west" => "south",
        "south" => "east",
        _ => "north",
    }
}

pub fn cw(d: &str) -> &'static str {
    match d {
        "north" => "east",
        "east" => "south",
        "south" => "west",
        _ => "north",
    }
}

pub const HORIZONTAL: [&str; 4] = ["north", "east", "south", "west"];

/// Octants on one side of the block.
pub fn side_mask(d: &str) -> u8 {
    match d {
        "north" => 0x0F,
        "south" => 0xF0,
        "west" => 0x55,
        "east" => 0xAA,
        "up" => HIGH,
        _ => LOW,
    }
}

/// Octants of stairs: the base half plus the step towards `facing`
/// (narrowed or widened by `shape`).
pub fn stairs_octs(facing: &str, half: &str, shape: &str) -> u8 {
    let (base, other) = if half == "top" { (HIGH, LOW) } else { (LOW, HIGH) };
    let f = side_mask(facing);
    let step = match shape {
        "outer_left" => f & side_mask(ccw(facing)),
        "outer_right" => f & side_mask(cw(facing)),
        "inner_left" => f | side_mask(ccw(facing)),
        "inner_right" => f | side_mask(cw(facing)),
        _ => f,
    };
    base | (other & step)
}

fn is_line(name: &str) -> bool {
    name.ends_with("_fence")
        || name.ends_with("_fence_gate")
        || name.ends_with("_pane")
        || name == "iron_bars"
        || (name.ends_with("_wall") && !name.contains("_wall_"))
}

fn is_multi(s: &BlockState) -> bool {
    let n = s.name();
    n.ends_with("_door") || n.ends_with("_bed") || matches!(s.prop("half"), Some("lower") | Some("upper"))
}

/// Octants covered at least half by the boxes of a shape.
fn octants_of(shape: &Shape) -> u8 {
    match shape {
        Shape::Full => FULL,
        Shape::Cross { .. } => 0,
        Shape::Boxes(boxes) => {
            let mut m = 0u8;
            for bit in 0..8u8 {
                let o = [(bit & 1) * 8, (bit >> 1 & 1) * 8, (bit >> 2 & 1) * 8];
                let mut vol = 0u32;
                for b in boxes {
                    let mut v = 1u32;
                    for a in 0..3 {
                        let lo = b.min[a].max(o[a]);
                        let hi = b.max[a].min(o[a] + 8);
                        v *= u32::from(hi.saturating_sub(lo));
                    }
                    vol += v;
                }
                if vol >= 256 {
                    m |= 1 << bit;
                }
            }
            m
        }
    }
}

pub fn classify(s: &BlockState, catalog: &BlockCatalog) -> Info {
    let name = s.name();
    let air = Info { cat: Cat::Air, octs: 0, opaque: false };
    if s.is_air() || matches!(name, "structure_void" | "light" | "barrier") {
        return air;
    }
    if matches!(name, "water" | "lava" | "bubble_column") {
        return Info { cat: Cat::Fluid, octs: 0, opaque: false };
    }
    if is_line(name) {
        return Info { cat: Cat::Line, octs: FULL, opaque: false };
    }
    if is_multi(s) {
        return Info { cat: Cat::Multi, octs: 0, opaque: false };
    }
    let octs = if name.ends_with("_stairs") {
        stairs_octs(
            s.prop("facing").unwrap_or("north"),
            s.prop("half").unwrap_or("bottom"),
            s.prop("shape").unwrap_or("straight"),
        )
    } else {
        octants_of(&shape_of(s))
    };
    if octs == 0 {
        return Info { cat: Cat::Decor, octs: 0, opaque: false };
    }
    let transparent = catalog.get(s.id()).is_some_and(|d| d.traits.transparent);
    Info { cat: Cat::Solid, octs, opaque: octs == FULL && !transparent }
}

/// Full, slab and stairs versions of a material (namespaced ids).
#[derive(Debug, Clone, Default)]
pub struct Variants {
    pub full: Option<String>,
    pub slab: Option<String>,
    pub stairs: Option<String>,
}

pub fn variants(s: &BlockState, catalog: &BlockCatalog) -> Variants {
    let name = s.name();
    let exists = |n: &str| catalog.get(n).is_some();
    let ns = |n: &str| format!("minecraft:{n}");
    let shaped = |n: &str| n.ends_with("_slab") || n.ends_with("_stairs");
    let stems: Vec<String> = if let Some(stem) = name.strip_suffix("_slab").or_else(|| name.strip_suffix("_stairs")) {
        vec![stem.to_owned()]
    } else {
        let mut v = vec![name.to_owned()];
        for suffix in ["s", "_block", "_planks"] {
            if let Some(st) = name.strip_suffix(suffix) {
                v.push(st.to_owned());
            }
        }
        v
    };
    let full = if shaped(name) {
        let stem = &stems[0];
        [format!("{stem}s"), stem.clone(), format!("{stem}_block"), format!("{stem}_planks")]
            .into_iter()
            .find(|n| exists(n) && !shaped(n))
            .map(|n| ns(&n))
    } else {
        Some(s.id().to_owned())
    };
    let find = |suffix: &str| stems.iter().map(|st| format!("{st}_{suffix}")).find(|n| exists(n)).map(|n| ns(&n));
    Variants { full, slab: find("slab"), stairs: find("stairs") }
}

/// `s` with some properties replaced (or added).
pub fn with_props(s: &BlockState, set: &[(&str, &str)]) -> BlockState {
    let mut props: Vec<(String, String)> = s.properties().map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
    for (k, v) in set {
        match props.iter_mut().find(|(pk, _)| pk == k) {
            Some(p) => p.1 = (*v).to_owned(),
            None => props.push(((*k).to_owned(), (*v).to_owned())),
        }
    }
    BlockState::new(s.id(), props)
}

/// Where a small block hangs from: the neighbour it needs, if any.
pub fn support_dir(s: &BlockState) -> Option<IVec3> {
    let n = s.name();
    let facing = s.prop("facing");
    if let Some(face) = s.prop("face") {
        return match face {
            "floor" => dir_vec("down"),
            "ceiling" => dir_vec("up"),
            _ => facing.and_then(dir_vec).map(|v| -v),
        };
    }
    if n.ends_with("wall_torch")
        || n.ends_with("_wall_sign")
        || n.ends_with("_wall_hanging_sign")
        || n.ends_with("_wall_banner")
        || n.ends_with("_wall_head")
        || n.ends_with("_wall_skull")
        || n.ends_with("_wall_fan")
        || n == "ladder"
        || n == "tripwire_hook"
    {
        return facing.and_then(dir_vec).map(|v| -v);
    }
    if s.prop("hanging") == Some("true")
        || (n.ends_with("_hanging_sign") && !n.contains("_wall_"))
        || matches!(
            n,
            "spore_blossom"
                | "hanging_roots"
                | "weeping_vines"
                | "weeping_vines_plant"
                | "cave_vines"
                | "cave_vines_plant"
        )
    {
        return dir_vec("up");
    }
    if matches!(n, "vine" | "glow_lichen" | "sculk_vein" | "resin_clump") {
        return ["north", "south", "west", "east", "up", "down"]
            .into_iter()
            .find(|d| s.prop(d) == Some("true"))
            .and_then(dir_vec);
    }
    if matches!(n, "chain" | "iron_chain" | "end_rod" | "lightning_rod") || n.ends_with("_chain") {
        return None;
    }
    dir_vec("down")
}

/// Directions along which a run of the same small block stays continuous
/// once doubled (carpets, rails, ladders, vines, chains...).
pub fn continuity(s: &BlockState) -> &'static [IVec3] {
    const H: &[IVec3] = &[IVec3::X, IVec3::Z];
    const V: &[IVec3] = &[IVec3::Y];
    const ALL: &[IVec3] = &[IVec3::X, IVec3::Y, IVec3::Z];
    let n = s.name();
    if n.ends_with("_carpet")
        || n.ends_with("rail")
        || matches!(n, "snow" | "redstone_wire" | "lily_pad" | "pink_petals" | "leaf_litter" | "wildflowers")
        || (n.ends_with("_trapdoor") && s.prop("open") != Some("true"))
    {
        return H;
    }
    if matches!(n, "ladder" | "vine" | "glow_lichen" | "sculk_vein" | "resin_clump") {
        return ALL;
    }
    if matches!(
        n,
        "weeping_vines"
            | "weeping_vines_plant"
            | "twisting_vines"
            | "twisting_vines_plant"
            | "cave_vines"
            | "cave_vines_plant"
            | "kelp"
            | "kelp_plant"
            | "sugar_cane"
            | "bamboo"
            | "scaffolding"
            | "pointed_dripstone"
    ) {
        return V;
    }
    if matches!(n, "chain" | "iron_chain" | "end_rod" | "lightning_rod") || n.ends_with("_chain") {
        return match s.prop("axis").or(s.prop("facing")) {
            Some("x") | Some("east") | Some("west") => &[IVec3::X],
            Some("z") | Some("north") | Some("south") => &[IVec3::Z],
            _ => V,
        };
    }
    &[]
}

/// Blocks a beacon pyramid is made of.
pub fn is_beacon_base(name: &str) -> bool {
    matches!(name, "iron_block" | "gold_block" | "diamond_block" | "emerald_block" | "netherite_block")
}
