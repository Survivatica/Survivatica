//! Tint colours for faces with a `tintindex`, following vanilla `BlockColors`
//! with plains-biome defaults (no biome information in a schematic).

use litestudio_schematic::BlockState;

pub const GRASS: [u8; 3] = [0x91, 0xBD, 0x59];
pub const FOLIAGE: [u8; 3] = [0x77, 0xAB, 0x2F];
pub const WATER: [u8; 3] = [0x3F, 0x76, 0xE4];
pub const SPRUCE: [u8; 3] = [0x61, 0x99, 0x61];
pub const BIRCH: [u8; 3] = [0x80, 0xA7, 0x55];
pub const MANGROVE: [u8; 3] = [0x92, 0xC6, 0x48];
pub const LILY_PAD: [u8; 3] = [0x20, 0x80, 0x30];
pub const ATTACHED_STEM: [u8; 3] = [0xE0, 0xC7, 0x1C];

/// Colour applied to the tinted faces of `state`, or None if it has no tint.
pub fn block_tint(state: &BlockState) -> Option<[u8; 3]> {
    let name = state.name();
    Some(match name {
        "grass_block" | "short_grass" | "grass" | "tall_grass" | "fern" | "large_fern" | "potted_fern"
        | "sugar_cane" | "bush" | "pink_petals" | "wildflowers" => GRASS,
        "oak_leaves" | "jungle_leaves" | "acacia_leaves" | "dark_oak_leaves" | "vine" => FOLIAGE,
        "spruce_leaves" => SPRUCE,
        "birch_leaves" => BIRCH,
        "mangrove_leaves" => MANGROVE,
        "water" | "bubble_column" | "water_cauldron" => WATER,
        "lily_pad" => LILY_PAD,
        "attached_melon_stem" | "attached_pumpkin_stem" => ATTACHED_STEM,
        "melon_stem" | "pumpkin_stem" => {
            // Stems grow from 0 to 7: clamp, or the green channel underflows.
            let age: u32 = state.prop("age").and_then(|a| a.parse::<u32>().ok()).unwrap_or(7).min(7);
            [(age * 32).min(255) as u8, (255 - age * 8) as u8, (age * 4) as u8]
        }
        "redstone_wire" => redstone(state.prop("power").and_then(|p| p.parse().ok()).unwrap_or(0)),
        _ => return None,
    })
}

/// Vanilla `RedStoneWireBlock` colour for a power level (0..=15).
pub fn redstone(power: u32) -> [u8; 3] {
    let f = power.min(15) as f32 / 15.0;
    let r = f * 0.6 + if f > 0.0 { 0.4 } else { 0.3 };
    let g = (f * f * 0.7 - 0.5).clamp(0.0, 1.0);
    let b = (f * f * 0.6 - 0.7).clamp(0.0, 1.0);
    [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8]
}

/// Deduplicated tint table; index 0 is white (no tint).
#[derive(Debug, Clone)]
pub struct TintTable {
    pub colors: Vec<[u8; 3]>,
}

impl Default for TintTable {
    fn default() -> Self {
        Self { colors: vec![[255; 3]] }
    }
}

impl TintTable {
    pub fn index(&mut self, color: [u8; 3]) -> u16 {
        if color == [255; 3] {
            return 0;
        }
        match self.colors.iter().position(|c| *c == color) {
            Some(i) => i as u16,
            None => {
                self.colors.push(color);
                (self.colors.len() - 1) as u16
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tints() {
        assert_eq!(block_tint(&BlockState::simple("grass_block")), Some(GRASS));
        assert_eq!(block_tint(&BlockState::simple("stone")), None);
        assert_eq!(redstone(0), [76, 0, 0]);
        assert_eq!(redstone(15), [255, 50, 0]); // vanilla truncates like Mth.color
        let stem = |age: &str| block_tint(&BlockState::new("minecraft:pumpkin_stem", [("age", age)]));
        assert_eq!(stem("0"), Some([0, 255, 0]));
        assert_eq!(stem("7"), Some([224, 199, 28]));
        assert_eq!(stem("99"), stem("7"), "out-of-range age is clamped");
        assert_eq!(stem("4000000000"), stem("7"));
        let mut t = TintTable::default();
        assert_eq!((t.index([255; 3]), t.index(GRASS), t.index(GRASS), t.index(WATER)), (0, 1, 1, 2));
    }
}
