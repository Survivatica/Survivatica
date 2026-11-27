//! Which block-state differences count when deciding whether a block "is built".

use litestudio_schematic::BlockState;
use rustc_hash::FxHashMap;

/// How strictly two block states must agree to count as the same block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PropertyFilter {
    /// Every property must match.
    Exact,
    /// Ignore properties that change in survival without the block being
    /// rebuilt (see [`VOLATILE_PROPERTIES`] and [`is_derived_connection`]).
    #[default]
    IgnoreVolatile,
    /// Only the block id matters.
    BlockOnly,
}

/// Properties ignored by [`PropertyFilter::IgnoreVolatile`].
///
/// Rule: a block whose type, orientation and shape choices match was built.
/// What the game recomputes from neighbours, redstone, growth, time or player
/// interaction afterwards is ignored, because a partial build legitimately
/// differs there and the remaining schematic cannot "re-place" it anyway.
///
/// * redstone / activity: `powered`, `power`, `lit`, `triggered`, `enabled`,
///   `extended`, `attached`, `disarmed`, `locked`, `sculk_sensor_phase`,
///   `shrieking`, `can_summon`, `bloom`, `charges`;
/// * growth / time: `age`, `stage`, `moisture`, `hatch`, `berries`, `honey_level`,
///   `bites`, `level` (cauldrons, composters, flowing fluids, light blocks);
/// * neighbour-derived: `distance` + `persistent` (leaves, scaffolding), `snowy`,
///   `in_wall` (fence gates), `bottom` (scaffolding), `signal_fire`, `instrument`,
///   `drag` (bubble columns), `tip`/`thickness` (dripstone), `short` (piston head);
/// * player toggles / settings: `open`, `occupied`, `has_book`, `has_record`,
///   `note`, `delay`, `mode` (comparators), `tilt`, `has_bottle_0..2`,
///   `slot_*_occupied`;
/// * `waterlogged`: the block itself is placed; water is a separate action that
///   a "remaining" schematic cannot express, so a dry block counts as built.
pub const VOLATILE_PROPERTIES: &[&str] = &[
    "powered",
    "power",
    "lit",
    "triggered",
    "enabled",
    "extended",
    "attached",
    "disarmed",
    "locked",
    "sculk_sensor_phase",
    "shrieking",
    "can_summon",
    "bloom",
    "charges",
    "age",
    "stage",
    "moisture",
    "hatch",
    "berries",
    "honey_level",
    "bites",
    "level",
    "distance",
    "persistent",
    "snowy",
    "in_wall",
    "bottom",
    "signal_fire",
    "instrument",
    "drag",
    "tip",
    "thickness",
    "short",
    "open",
    "occupied",
    "has_book",
    "has_record",
    "note",
    "delay",
    "mode",
    "tilt",
    "has_bottle_0",
    "has_bottle_1",
    "has_bottle_2",
    "waterlogged",
];

/// Properties the game derives from neighbours for these blocks: fence/wall/
/// pane connections, redstone wire sides, stair and rail shapes, chest halves.
/// (Vines, glow lichen and other multiface blocks keep their faces: those are placed.)
pub fn is_derived_connection(block: &str, prop: &str) -> bool {
    let connector = block.ends_with("_fence")
        || block.ends_with("_wall")
        || block.ends_with("_pane")
        || matches!(block, "iron_bars" | "redstone_wire" | "tripwire" | "chorus_plant" | "fire")
        || block.ends_with("_mushroom_block")
        || block == "mushroom_stem";
    match prop {
        "north" | "east" | "south" | "west" | "up" | "down" => connector,
        "shape" => block.ends_with("_stairs") || block.ends_with("rail"),
        "type" => matches!(block, "chest" | "trapped_chest"),
        _ => false,
    }
}

/// Block ids renamed by Mojang: the same block under its old name.
const LEGACY_IDS: &[(&str, &str)] = &[
    ("minecraft:grass", "minecraft:short_grass"),
    ("minecraft:grass_path", "minecraft:dirt_path"),
    ("minecraft:chain", "minecraft:iron_chain"),
];

/// States that mean "nothing here" for comparison purposes.
pub fn is_air_like(state: &BlockState) -> bool {
    matches!(state.id(), "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air" | "minecraft:structure_void")
}

/// Canonical text key of a state under a filter.
pub fn canonical_key(state: &BlockState, filter: PropertyFilter) -> String {
    let id = LEGACY_IDS.iter().find(|(old, _)| *old == state.id()).map_or(state.id(), |(_, new)| new);
    if filter == PropertyFilter::BlockOnly {
        return id.to_owned();
    }
    let name = id.split_once(':').map_or(id, |(_, n)| n);
    let mut key = id.to_owned();
    for (k, v) in state.properties() {
        if filter == PropertyFilter::IgnoreVolatile
            && (VOLATILE_PROPERTIES.contains(&k)
                || k.starts_with("slot_") && k.ends_with("_occupied")
                || is_derived_connection(name, k))
        {
            continue;
        }
        key.push('|');
        key.push_str(k);
        key.push('=');
        key.push_str(v);
    }
    key
}

/// Interns canonical keys into small integers shared by both schematics.
#[derive(Default)]
pub(crate) struct Interner {
    ids: FxHashMap<String, u32>,
}

/// Canonical id meaning "air-like": never matches anything.
pub(crate) const AIR: u32 = u32::MAX;

impl Interner {
    pub fn id(&mut self, state: &BlockState, filter: PropertyFilter) -> u32 {
        if is_air_like(state) {
            return AIR;
        }
        let key = canonical_key(state, filter);
        let next = self.ids.len() as u32;
        *self.ids.entry(key).or_insert(next)
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(id: &str, props: &[(&str, &str)]) -> BlockState {
        BlockState::new(id, props.iter().copied())
    }

    #[test]
    fn volatile_properties_are_ignored() {
        let a = st("oak_leaves", &[("distance", "1"), ("persistent", "true"), ("waterlogged", "false")]);
        let b = st("oak_leaves", &[("distance", "7"), ("persistent", "false"), ("waterlogged", "true")]);
        assert_eq!(
            canonical_key(&a, PropertyFilter::IgnoreVolatile),
            canonical_key(&b, PropertyFilter::IgnoreVolatile)
        );
        assert_ne!(canonical_key(&a, PropertyFilter::Exact), canonical_key(&b, PropertyFilter::Exact));
    }

    #[test]
    fn orientation_still_matters() {
        let a = st("oak_stairs", &[("facing", "north"), ("shape", "straight")]);
        let b = st("oak_stairs", &[("facing", "south"), ("shape", "inner_left")]);
        let c = st("oak_stairs", &[("facing", "north"), ("shape", "outer_right")]);
        let f = PropertyFilter::IgnoreVolatile;
        assert_ne!(canonical_key(&a, f), canonical_key(&b, f));
        assert_eq!(canonical_key(&a, f), canonical_key(&c, f), "stair shape comes from neighbours");
        assert_eq!(canonical_key(&a, PropertyFilter::BlockOnly), canonical_key(&b, PropertyFilter::BlockOnly));
    }

    #[test]
    fn fence_connections_ignored_but_vine_faces_kept() {
        let f = PropertyFilter::IgnoreVolatile;
        let a = st("oak_fence", &[("north", "true")]);
        let b = st("oak_fence", &[("north", "false")]);
        assert_eq!(canonical_key(&a, f), canonical_key(&b, f));
        let v1 = st("vine", &[("north", "true")]);
        let v2 = st("vine", &[("north", "false")]);
        assert_ne!(canonical_key(&v1, f), canonical_key(&v2, f));
    }

    #[test]
    fn legacy_ids_and_air() {
        let f = PropertyFilter::Exact;
        assert_eq!(canonical_key(&st("grass", &[]), f), canonical_key(&st("short_grass", &[]), f));
        let mut i = Interner::default();
        assert_eq!(i.id(&st("cave_air", &[]), f), AIR);
    }
}
