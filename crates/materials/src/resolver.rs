use litestudio_schematic::BlockState;

use crate::StackSizes;

/// How water, lava and powder snow are counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FluidPolicy {
    /// Fluids cost nothing (renewable, usually placed from an infinite source).
    #[default]
    Ignore,
    /// Each *source* block costs one bucket (stack size 1).
    Bucket,
}

/// Blocks that never cost an item.
const NO_ITEM: &[&str] = &[
    "air",
    "cave_air",
    "void_air",
    "piston_head",
    "moving_piston",
    "fire",
    "soul_fire",
    "nether_portal",
    "end_portal",
    "end_gateway",
    "frosted_ice",
    "bubble_column",
];

/// Blocks whose item has a different name (pattern cases are handled in code).
const RENAMED: &[(&str, &str)] = &[
    ("tall_seagrass", "seagrass"),
    ("redstone_wire", "redstone"),
    ("tripwire", "string"),
    ("cocoa", "cocoa_beans"),
    ("wheat", "wheat_seeds"),
    ("carrots", "carrot"),
    ("potatoes", "potato"),
    ("beetroots", "beetroot_seeds"),
    ("torchflower_crop", "torchflower_seeds"),
    ("pitcher_crop", "pitcher_pod"),
    ("pumpkin_stem", "pumpkin_seeds"),
    ("attached_pumpkin_stem", "pumpkin_seeds"),
    ("melon_stem", "melon_seeds"),
    ("attached_melon_stem", "melon_seeds"),
    ("kelp_plant", "kelp"),
    ("bamboo_sapling", "bamboo"),
    ("sweet_berry_bush", "sweet_berries"),
    ("weeping_vines_plant", "weeping_vines"),
    ("twisting_vines_plant", "twisting_vines"),
    ("cave_vines", "glow_berries"),
    ("cave_vines_plant", "glow_berries"),
    ("big_dripleaf_stem", "big_dripleaf"),
    ("water_cauldron", "cauldron"),
    ("lava_cauldron", "cauldron"),
    ("powder_snow_cauldron", "cauldron"),
    ("wall_torch", "torch"),
    ("potted_bamboo", "bamboo"),
];

/// IDs renamed by Mojang; old schematics keep the old names.
const LEGACY_RENAMES: &[(&str, &str)] = &[
    ("grass", "short_grass"),    // 1.20.3
    ("grass_path", "dirt_path"), // 1.17
    ("chain", "iron_chain"),     // 1.21.9
];

const FLUIDS: &[(&str, &str)] =
    &[("water", "water_bucket"), ("lava", "lava_bucket"), ("powder_snow", "powder_snow_bucket")];

/// Properties that encode "several items in one block", with their vanilla maximum.
const COUNT_PROPERTIES: &[(&str, u32)] =
    &[("candles", 4), ("pickles", 4), ("eggs", 4), ("layers", 8), ("flower_amount", 4), ("segment_amount", 4)];

const WALL_VARIANTS: &[(&str, &str)] = &[
    ("_wall_hanging_sign", "_hanging_sign"),
    ("_wall_sign", "_sign"),
    ("_wall_banner", "_banner"),
    ("_wall_torch", "_torch"),
    ("_wall_skull", "_skull"),
    ("_wall_head", "_head"),
    ("_wall_fan", "_fan"),
];

fn lookup(table: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

fn ns(name: &str) -> String {
    format!("minecraft:{name}")
}

/// Maps a block state to the items a survival player needs to place it.
///
/// Follows Litematica's material list for the common cases: double slabs cost
/// 2, upper halves of doors / tall plants and bed heads cost 0, candles / sea
/// pickles / turtle eggs / snow layers / petals use their count property, wall
/// variants map to their floor item, potted plants cost a pot plus the plant.
#[derive(Debug, Clone, Copy, Default)]
pub struct BlockItemResolver {
    pub fluids: FluidPolicy,
}

impl BlockItemResolver {
    pub fn new(fluids: FluidPolicy) -> Self {
        Self { fluids }
    }

    fn stacks(&self) -> &'static StackSizes {
        StackSizes::embedded()
    }

    /// Items (namespaced id, count) needed to place `state`.
    pub fn items_for_state(&self, state: &BlockState) -> Vec<(String, u32)> {
        if !state.is_vanilla() {
            // Modded block: best effort, same-named item.
            return vec![(state.id().to_owned(), 1)];
        }
        let mut name = state.name();
        if !self.stacks().known_item(name)
            && let Some(new) = lookup(LEGACY_RENAMES, name)
        {
            name = new;
        }
        if NO_ITEM.contains(&name) {
            return Vec::new();
        }
        if let Some(bucket) = lookup(FLUIDS, name) {
            let source = state.prop("level").unwrap_or("0") == "0";
            return if self.fluids == FluidPolicy::Bucket && source { vec![(ns(bucket), 1)] } else { Vec::new() };
        }
        // Parts placed together with another part.
        if state.prop("half") == Some("upper") {
            return Vec::new();
        }
        if name.ends_with("_bed") && state.prop("part") == Some("head") {
            return Vec::new();
        }

        let mut count = 1;
        if name.ends_with("_slab") && state.prop("type") == Some("double") {
            count = 2;
        }
        if let Some(n) = COUNT_PROPERTIES.iter().find_map(|&(p, max)| item_count(state.prop(p)?, max)) {
            count = n;
        }

        if let Some(plant) = name.strip_prefix("potted_") {
            let plant = lookup(RENAMED, name).unwrap_or(plant);
            let plant = match plant {
                "azalea_bush" => "azalea",
                "flowering_azalea_bush" => "flowering_azalea",
                p => p,
            };
            return vec![(ns("flower_pot"), 1), (ns(plant), 1)];
        }
        if let Some(candle) = name.strip_suffix("_cake").filter(|_| name.ends_with("candle_cake")) {
            return vec![(ns("cake"), 1), (ns(candle), 1)];
        }
        vec![(ns(&self.item_name_for_block(name)), count)]
    }

    /// Item name (no namespace) placing block `name` (no namespace).
    pub fn item_name_for_block(&self, name: &str) -> String {
        if let Some(r) = lookup(RENAMED, name) {
            return r.to_owned();
        }
        if self.stacks().known_item(name) {
            return name.to_owned();
        }
        for (wall, floor) in WALL_VARIANTS {
            if let Some(base) = name.strip_suffix(wall) {
                return format!("{base}{floor}");
            }
        }
        name.to_owned()
    }
}

/// Items counted by a count property's `value`, within `1..=max` (vanilla
/// never goes beyond `max`, and a block always costs at least one item).
/// `None` when the value is not a number.
fn item_count(value: &str, max: u32) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // All digits: parsing only fails on overflow.
    Some(value.parse().unwrap_or(u32::MAX).clamp(1, max))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bs(id: &str, props: &[(&str, &str)]) -> BlockState {
        BlockState::new(id, props.iter().copied())
    }

    fn items(s: &BlockState) -> Vec<(String, u32)> {
        BlockItemResolver::default().items_for_state(s)
    }

    fn v(list: &[(&str, u32)]) -> Vec<(String, u32)> {
        list.iter().map(|(i, c)| ((*i).to_owned(), *c)).collect()
    }

    #[test]
    fn rules() {
        let cases: &[(BlockState, Vec<(String, u32)>)] = &[
            (bs("oak_slab", &[("type", "double")]), v(&[("minecraft:oak_slab", 2)])),
            (bs("oak_door", &[("half", "upper")]), v(&[])),
            (bs("oak_door", &[("half", "lower")]), v(&[("minecraft:oak_door", 1)])),
            (bs("red_bed", &[("part", "head")]), v(&[])),
            (bs("sea_pickle", &[("pickles", "4")]), v(&[("minecraft:sea_pickle", 4)])),
            (bs("snow", &[("layers", "5")]), v(&[("minecraft:snow", 5)])),
            (bs("candle", &[("candles", "3")]), v(&[("minecraft:candle", 3)])),
            (bs("oak_wall_sign", &[]), v(&[("minecraft:oak_sign", 1)])),
            (bs("wall_torch", &[]), v(&[("minecraft:torch", 1)])),
            (bs("potted_poppy", &[]), v(&[("minecraft:flower_pot", 1), ("minecraft:poppy", 1)])),
            (bs("potted_azalea_bush", &[]), v(&[("minecraft:flower_pot", 1), ("minecraft:azalea", 1)])),
            (bs("potted_bamboo", &[]), v(&[("minecraft:flower_pot", 1), ("minecraft:bamboo", 1)])),
            (bs("red_candle_cake", &[]), v(&[("minecraft:cake", 1), ("minecraft:red_candle", 1)])),
            (bs("candle_cake", &[]), v(&[("minecraft:cake", 1), ("minecraft:candle", 1)])),
            (bs("grass", &[]), v(&[("minecraft:short_grass", 1)])),
            (bs("chain", &[]), v(&[("minecraft:iron_chain", 1)])),
            (bs("water", &[("level", "0")]), v(&[])),
            (bs("nether_portal", &[("axis", "x")]), v(&[])),
            (bs("wheat", &[("age", "7")]), v(&[("minecraft:wheat_seeds", 1)])),
            (bs("mymod:thing", &[]), v(&[("mymod:thing", 1)])),
        ];
        for (state, expected) in cases {
            assert_eq!(&items(state), expected, "{state}");
        }
    }

    #[test]
    fn count_properties_are_clamped_to_vanilla_maxima() {
        let cases = [
            (bs("candle", &[("candles", "1000000")]), 4),
            (bs("candle", &[("candles", "99999999999999999999999")]), 4),
            (bs("candle", &[("candles", "0")]), 1),
            (bs("sea_pickle", &[("pickles", "9")]), 4),
            (bs("turtle_egg", &[("eggs", "7")]), 4),
            (bs("snow", &[("layers", "8")]), 8),
            (bs("snow", &[("layers", "12")]), 8),
            (bs("pink_petals", &[("flower_amount", "5")]), 4),
            (bs("leaf_litter", &[("segment_amount", "40")]), 4),
        ];
        for (state, count) in cases {
            assert_eq!(items(&state)[0].1, count, "{state}");
        }
    }

    #[test]
    fn fluids_as_buckets() {
        let r = BlockItemResolver::new(FluidPolicy::Bucket);
        assert_eq!(r.items_for_state(&bs("water", &[("level", "0")])), v(&[("minecraft:water_bucket", 1)]));
        assert_eq!(r.items_for_state(&bs("water", &[("level", "3")])), v(&[]));
    }

    #[test]
    fn every_block_of_the_data_version_resolves_to_a_known_item() {
        let r = BlockItemResolver::default();
        let st = StackSizes::embedded();
        let mut n = 0;
        for b in st.blocks() {
            for (item, _) in r.items_for_state(&BlockState::simple(b)) {
                assert!(st.known_item(&item), "{b} -> {item}");
            }
            n += 1;
        }
        assert_eq!(n, 1166);
    }
}
