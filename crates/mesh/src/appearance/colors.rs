//! Flat colours per block name.
//!
//! No Minecraft textures are shipped (they are Mojang's assets), so the viewer
//! colours blocks from their names: an explicit table for common blocks, then
//! dye colours, wood families and material keywords, then a stable hash.
//! A texture pack loader can replace this later without touching the mesher.

pub type Rgb = [u8; 3];

const DYES: [(&str, Rgb); 16] = [
    ("light_blue", [58, 175, 217]),
    ("light_gray", [142, 142, 134]),
    ("white", [233, 236, 236]),
    ("orange", [240, 118, 19]),
    ("magenta", [189, 68, 179]),
    ("yellow", [248, 197, 39]),
    ("lime", [112, 185, 25]),
    ("pink", [237, 141, 172]),
    ("gray", [62, 68, 71]),
    ("cyan", [21, 137, 145]),
    ("purple", [121, 42, 172]),
    ("blue", [53, 57, 157]),
    ("brown", [114, 71, 40]),
    ("green", [84, 109, 27]),
    ("red", [161, 39, 34]),
    ("black", [20, 21, 25]),
];

/// (wood name, planks, log bark, leaves)
const WOODS: [(&str, Rgb, Rgb, Rgb); 12] = [
    ("dark_oak", [66, 43, 20], [60, 46, 26], [57, 92, 27]),
    ("pale_oak", [227, 217, 214], [92, 86, 82], [138, 145, 135]),
    ("oak", [162, 130, 78], [109, 85, 50], [72, 119, 33]),
    ("spruce", [114, 84, 48], [58, 37, 16], [56, 88, 56]),
    ("birch", [192, 175, 121], [216, 215, 210], [106, 139, 64]),
    ("jungle", [160, 115, 80], [85, 67, 25], [52, 132, 25]),
    ("acacia", [168, 90, 50], [103, 96, 86], [79, 116, 26]),
    ("mangrove", [117, 54, 48], [83, 66, 41], [72, 120, 37]),
    ("cherry", [226, 178, 172], [54, 33, 44], [229, 172, 195]),
    ("bamboo", [193, 173, 80], [125, 143, 44], [99, 140, 45]),
    ("crimson", [101, 48, 70], [93, 26, 30], [125, 9, 10]),
    ("warped", [43, 104, 99], [57, 103, 103], [22, 119, 121]),
];

const EXACT: &[(&str, Rgb)] = &[
    ("stone", [125, 125, 125]),
    ("cobblestone", [118, 118, 118]),
    ("mossy_cobblestone", [101, 118, 85]),
    ("smooth_stone", [158, 158, 158]),
    ("stone_bricks", [122, 121, 122]),
    ("mossy_stone_bricks", [115, 121, 105]),
    ("cracked_stone_bricks", [118, 117, 118]),
    ("chiseled_stone_bricks", [119, 118, 119]),
    ("granite", [149, 103, 85]),
    ("polished_granite", [154, 106, 89]),
    ("diorite", [188, 188, 188]),
    ("polished_diorite", [192, 193, 194]),
    ("andesite", [136, 136, 136]),
    ("polished_andesite", [132, 134, 133]),
    ("deepslate", [80, 80, 82]),
    ("cobbled_deepslate", [77, 77, 80]),
    ("tuff", [108, 109, 102]),
    ("calcite", [223, 224, 220]),
    ("dirt", [134, 96, 67]),
    ("coarse_dirt", [119, 85, 59]),
    ("rooted_dirt", [144, 103, 76]),
    ("grass_block", [95, 159, 53]),
    ("podzol", [91, 63, 24]),
    ("mycelium", [111, 99, 105]),
    ("mud", [60, 57, 60]),
    ("packed_mud", [142, 106, 79]),
    ("mud_bricks", [137, 103, 79]),
    ("clay", [160, 166, 179]),
    ("farmland", [81, 44, 15]),
    ("dirt_path", [148, 121, 65]),
    ("sand", [219, 207, 163]),
    ("red_sand", [190, 102, 33]),
    ("gravel", [131, 127, 126]),
    ("suspicious_sand", [217, 204, 159]),
    ("sandstone", [216, 203, 155]),
    ("red_sandstone", [186, 99, 29]),
    ("water", [63, 118, 228]),
    ("lava", [207, 92, 20]),
    ("ice", [145, 183, 253]),
    ("packed_ice", [141, 180, 250]),
    ("blue_ice", [116, 167, 253]),
    ("snow", [249, 254, 254]),
    ("snow_block", [249, 254, 254]),
    ("powder_snow", [248, 253, 253]),
    ("obsidian", [15, 10, 24]),
    ("crying_obsidian", [32, 10, 60]),
    ("bedrock", [85, 85, 85]),
    ("netherrack", [97, 38, 38]),
    ("soul_sand", [81, 62, 50]),
    ("soul_soil", [75, 57, 46]),
    ("basalt", [80, 81, 86]),
    ("smooth_basalt", [72, 72, 78]),
    ("blackstone", [42, 36, 41]),
    ("glowstone", [171, 131, 84]),
    ("shroomlight", [240, 146, 70]),
    ("magma_block", [142, 63, 31]),
    ("end_stone", [219, 222, 158]),
    ("end_stone_bricks", [218, 224, 162]),
    ("purpur_block", [169, 125, 169]),
    ("purpur_pillar", [171, 129, 171]),
    ("quartz_block", [235, 229, 222]),
    ("smooth_quartz", [235, 229, 222]),
    ("prismarine", [99, 156, 151]),
    ("prismarine_bricks", [99, 171, 158]),
    ("dark_prismarine", [51, 91, 75]),
    ("sea_lantern", [172, 199, 190]),
    ("bricks", [150, 97, 83]),
    ("nether_bricks", [44, 21, 26]),
    ("red_nether_bricks", [69, 7, 9]),
    ("terracotta", [152, 94, 67]),
    ("hay_block", [166, 136, 38]),
    ("bone_block", [229, 225, 207]),
    ("honey_block", [251, 185, 52]),
    ("slime_block", [111, 192, 91]),
    ("moss_block", [89, 109, 45]),
    ("pale_moss_block", [107, 112, 104]),
    ("sculk", [12, 29, 36]),
    ("dripstone_block", [134, 107, 92]),
    ("pointed_dripstone", [129, 102, 89]),
    ("amethyst_block", [133, 97, 191]),
    ("budding_amethyst", [132, 96, 186]),
    ("coal_block", [16, 15, 15]),
    ("iron_block", [220, 220, 220]),
    ("gold_block", [246, 208, 61]),
    ("diamond_block", [98, 237, 228]),
    ("emerald_block", [42, 203, 87]),
    ("lapis_block", [30, 67, 140]),
    ("redstone_block", [175, 24, 5]),
    ("netherite_block", [66, 61, 63]),
    ("copper_block", [192, 107, 79]),
    ("raw_iron_block", [166, 135, 107]),
    ("raw_gold_block", [221, 169, 46]),
    ("raw_copper_block", [154, 105, 79]),
    ("melon", [111, 144, 30]),
    ("pumpkin", [198, 118, 24]),
    ("carved_pumpkin", [198, 118, 24]),
    ("jack_o_lantern", [214, 152, 52]),
    ("cactus", [85, 127, 43]),
    ("sugar_cane", [148, 192, 101]),
    ("bamboo", [93, 144, 19]),
    ("bookshelf", [117, 94, 59]),
    ("chiseled_bookshelf", [120, 96, 60]),
    ("crafting_table", [129, 106, 70]),
    ("furnace", [110, 110, 110]),
    ("blast_furnace", [108, 108, 107]),
    ("smoker", [107, 90, 70]),
    ("chest", [162, 115, 48]),
    ("trapped_chest", [162, 115, 48]),
    ("barrel", [134, 100, 58]),
    ("ender_chest", [21, 31, 34]),
    ("tnt", [182, 61, 41]),
    ("sponge", [195, 192, 74]),
    ("wet_sponge", [171, 181, 70]),
    ("target", [226, 170, 157]),
    ("note_block", [88, 58, 40]),
    ("jukebox", [93, 64, 47]),
    ("beacon", [117, 220, 215]),
    ("redstone_lamp", [95, 54, 30]),
    ("observer", [98, 98, 98]),
    ("piston", [153, 127, 85]),
    ("sticky_piston", [130, 140, 85]),
    ("dispenser", [110, 110, 110]),
    ("dropper", [110, 110, 110]),
    ("hopper", [67, 67, 70]),
    ("cauldron", [60, 60, 64]),
    ("anvil", [68, 68, 68]),
    ("rail", [125, 112, 92]),
    ("redstone_wire", [200, 20, 10]),
    ("torch", [255, 200, 80]),
    ("lantern", [100, 90, 80]),
    ("chain", [55, 60, 70]),
    ("iron_chain", [55, 60, 70]),
    ("iron_bars", [110, 112, 112]),
    ("ladder", [124, 98, 58]),
    ("scaffolding", [175, 140, 80]),
    ("cobweb", [228, 233, 234]),
    ("glass", [190, 220, 230]),
    ("tinted_glass", [44, 38, 46]),
    ("nether_portal", [110, 40, 200]),
    ("bell", [252, 229, 96]),
    ("flower_pot", [124, 68, 53]),
    ("vine", [56, 95, 31]),
    ("lily_pad", [32, 128, 48]),
    ("seagrass", [41, 120, 40]),
    ("kelp", [87, 140, 45]),
    ("short_grass", [90, 140, 50]),
    ("tall_grass", [90, 140, 50]),
    ("fern", [80, 125, 50]),
    ("dead_bush", [107, 79, 40]),
    ("brown_mushroom_block", [149, 111, 81]),
    ("red_mushroom_block", [200, 46, 45]),
    ("mushroom_stem", [203, 196, 185]),
    ("dried_kelp_block", [50, 58, 38]),
    ("reinforced_deepslate", [80, 83, 79]),
    ("lodestone", [147, 149, 152]),
    ("respawn_anchor", [75, 23, 140]),
    ("enchanting_table", [128, 33, 40]),
    ("lectern", [173, 137, 83]),
    ("composter", [112, 70, 32]),
    ("cake", [248, 222, 214]),
];

/// Keyword fallbacks, checked in order (first match wins).
const KEYWORDS: &[(&str, Rgb)] = &[
    ("oxidized", [82, 162, 132]),
    ("weathered", [108, 153, 110]),
    ("exposed", [161, 125, 103]),
    ("copper", [192, 107, 79]),
    ("deepslate", [70, 70, 72]),
    ("blackstone", [42, 36, 41]),
    ("red_sandstone", [186, 99, 29]),
    ("sandstone", [216, 203, 155]),
    ("prismarine", [99, 156, 151]),
    ("quartz", [235, 229, 222]),
    ("purpur", [169, 125, 169]),
    ("end_stone", [219, 222, 158]),
    ("red_nether", [69, 7, 9]),
    ("nether_brick", [44, 21, 26]),
    ("mossy", [101, 118, 85]),
    ("tuff", [108, 109, 102]),
    ("mud_brick", [137, 103, 79]),
    ("resin", [217, 99, 25]),
    ("brick", [150, 97, 83]),
    ("andesite", [136, 136, 136]),
    ("diorite", [188, 188, 188]),
    ("granite", [149, 103, 85]),
    ("cobblestone", [118, 118, 118]),
    ("stone", [125, 125, 125]),
    ("basalt", [80, 81, 86]),
    ("amethyst", [133, 97, 191]),
    ("coral", [200, 90, 140]),
    ("ice", [145, 183, 253]),
    ("snow", [249, 254, 254]),
    ("iron", [200, 200, 200]),
    ("gold", [246, 208, 61]),
    ("diamond", [98, 237, 228]),
    ("emerald", [42, 203, 87]),
    ("lapis", [30, 67, 140]),
    ("redstone", [175, 24, 5]),
    ("netherite", [66, 61, 63]),
    ("sculk", [12, 29, 36]),
    ("moss", [89, 109, 45]),
    ("glass", [190, 220, 230]),
    ("torch", [255, 200, 80]),
    ("lantern", [100, 90, 80]),
    ("candle", [230, 210, 160]),
    ("rail", [125, 112, 92]),
    ("mushroom", [180, 60, 50]),
    ("tulip", [220, 80, 60]),
    ("sapling", [70, 120, 40]),
    ("vine", [56, 95, 31]),
    ("roots", [120, 90, 60]),
    ("sign", [162, 130, 78]),
    ("head", [180, 160, 140]),
    ("skull", [200, 200, 190]),
    ("anvil", [68, 68, 68]),
    ("dripleaf", [95, 140, 40]),
    ("bush", [80, 120, 45]),
    ("grass", [90, 140, 50]),
    ("crop", [120, 160, 60]),
];

fn tint(c: Rgb, f: f32) -> Rgb {
    c.map(|v| (f32::from(v) * f).clamp(0.0, 255.0) as u8)
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|i| (f32::from(a[i]) * (1.0 - t) + f32::from(b[i]) * t) as u8)
}

/// Colour of a block from its id without namespace.
pub fn block_color(name: &str) -> Rgb {
    if let Some((_, c)) = EXACT.iter().find(|(n, _)| *n == name) {
        return *c;
    }
    // Dye-coloured families.
    for (dye, c) in DYES {
        if let Some(rest) = name.strip_prefix(dye).and_then(|r| r.strip_prefix('_')) {
            return match rest {
                r if r.contains("terracotta") && !r.contains("glazed") => mix(c, [152, 94, 67], 0.55),
                r if r.contains("concrete_powder") => mix(c, [255, 255, 255], 0.2),
                r if r.contains("glazed") => mix(c, [255, 255, 255], 0.1),
                _ => c,
            };
        }
    }
    // Wood families.
    for (wood, planks, bark, leaves) in WOODS {
        if name.contains(wood) {
            return if name.contains("leaves") {
                leaves
            } else if name.contains("stripped") || name.contains("planks") {
                planks
            } else if name.ends_with("_log")
                || name.ends_with("_wood")
                || name.ends_with("_stem")
                || name.ends_with("_hyphae")
            {
                bark
            } else if name.contains("wart_block") || name.contains("nylium") {
                leaves
            } else {
                planks
            };
        }
    }
    if name.contains("leaves") {
        return [72, 119, 33];
    }
    if let Some((_, c)) = KEYWORDS.iter().find(|(k, _)| name.contains(k)) {
        return *c;
    }
    hashed(name)
}

/// Deterministic muted colour for unknown (e.g. modded) blocks.
fn hashed(name: &str) -> Rgb {
    let h = name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    let c = [(h >> 8) as u8, (h >> 24) as u8, (h >> 40) as u8];
    tint(mix(c, [128, 128, 128], 0.5), 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_resolve() {
        assert_eq!(block_color("white_wool"), DYES[2].1);
        assert_eq!(block_color("light_blue_concrete"), DYES[0].1);
        assert_eq!(block_color("spruce_planks"), WOODS[3].1);
        assert_eq!(block_color("dark_oak_log"), WOODS[0].2);
        assert_eq!(block_color("stone"), [125, 125, 125]);
        assert_eq!(block_color("mossy_stone_brick_stairs"), [101, 118, 85]);
        assert_eq!(block_color("weird_mod_block"), block_color("weird_mod_block"));
    }
}
