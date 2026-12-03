//! Decorative variants folded into their base block: `cracked_stone_bricks`
//! → `stone_bricks`, `stripped_oak_log` → `oak_log`, `mossy_cobblestone_wall`
//! → `cobblestone_wall`...

use litestudio_materials::BlockCatalog;

use crate::class::{Class, vanilla_name};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Variant {
    Stripped,
    Mossy,
    Cracked,
    Chiseled,
    Polished,
    Smooth,
    Cut,
}

impl Variant {
    pub const ALL: [Variant; 7] = [
        Variant::Stripped,
        Variant::Mossy,
        Variant::Cracked,
        Variant::Chiseled,
        Variant::Polished,
        Variant::Smooth,
        Variant::Cut,
    ];

    pub fn prefix(self) -> &'static str {
        match self {
            Variant::Stripped => "stripped_",
            Variant::Mossy => "mossy_",
            Variant::Cracked => "cracked_",
            Variant::Chiseled => "chiseled_",
            Variant::Polished => "polished_",
            Variant::Smooth => "smooth_",
            Variant::Cut => "cut_",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Variant::Stripped => "Stripped",
            Variant::Mossy => "Mossy",
            Variant::Cracked => "Cracked",
            Variant::Chiseled => "Chiseled",
            Variant::Polished => "Polished",
            Variant::Smooth => "Smooth",
            Variant::Cut => "Cut",
        }
    }

    /// (variant, base) example.
    pub fn example(self) -> (&'static str, &'static str) {
        match self {
            Variant::Stripped => ("stripped_oak_log", "oak_log"),
            Variant::Mossy => ("mossy_stone_bricks", "stone_bricks"),
            Variant::Cracked => ("cracked_deepslate_tiles", "deepslate_tiles"),
            Variant::Chiseled => ("chiseled_sandstone", "sandstone"),
            Variant::Polished => ("polished_andesite", "andesite"),
            Variant::Smooth => ("smooth_quartz", "quartz_block"),
            Variant::Cut => ("cut_sandstone_slab", "sandstone_slab"),
        }
    }

    /// Variants that look close enough to fold by default.
    pub fn default_on(self) -> bool {
        matches!(self, Variant::Stripped | Variant::Mossy | Variant::Cracked | Variant::Chiseled)
    }
}

/// Base block of `id` for one variant, if it exists with the same form.
/// Only vanilla blocks have one (`mymod:cracked_stone_bricks` is not folded).
pub fn base_of(id: &str, variant: Variant) -> Option<String> {
    let catalog = BlockCatalog::embedded();
    let rest = vanilla_name(id)?.strip_prefix(variant.prefix())?;
    let candidates = [rest.to_owned(), format!("{rest}_block")];
    let base = candidates.into_iter().find(|n| catalog.get(n).is_some())?;
    let base = format!("minecraft:{base}");
    let (from, to) = (Class::of(id), Class::of(&base));
    (!from.functional && !to.functional && from.form == to.form && from.light == to.light).then_some(base)
}

/// Fold `id` through the enabled variants until nothing changes
/// (`cracked_polished_blackstone_bricks` → `polished_blackstone_bricks` → ...).
pub fn fold(id: &str, enabled: &[Variant]) -> Option<String> {
    let mut current: Option<String> = None;
    for _ in 0..4 {
        let at = current.as_deref().unwrap_or(id);
        match enabled.iter().find_map(|&v| base_of(at, v)) {
            Some(next) => current = Some(next),
            None => break,
        }
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bases() {
        let b = |id, v| base_of(id, v);
        assert_eq!(b("minecraft:stripped_oak_log", Variant::Stripped).as_deref(), Some("minecraft:oak_log"));
        assert_eq!(b("minecraft:stripped_bamboo_block", Variant::Stripped).as_deref(), Some("minecraft:bamboo_block"));
        assert_eq!(
            b("minecraft:mossy_stone_brick_stairs", Variant::Mossy).as_deref(),
            Some("minecraft:stone_brick_stairs")
        );
        assert_eq!(b("minecraft:smooth_quartz", Variant::Smooth).as_deref(), Some("minecraft:quartz_block"));
        assert_eq!(b("minecraft:chiseled_quartz_block", Variant::Chiseled).as_deref(), Some("minecraft:quartz_block"));
        assert_eq!(b("minecraft:polished_blackstone_bricks", Variant::Polished), None);
        assert_eq!(b("minecraft:chiseled_bookshelf", Variant::Chiseled), None, "functional");
        assert_eq!(b("minecraft:stone", Variant::Cracked), None);
        assert_eq!(b("mymod:cracked_stone_bricks", Variant::Cracked), None, "modded");
        assert_eq!(fold("mymod:stripped_oak_log", &Variant::ALL), None);
    }

    #[test]
    fn folding_chains() {
        let all = Variant::ALL;
        assert_eq!(
            fold("minecraft:cracked_polished_blackstone_bricks", &all).as_deref(),
            Some("minecraft:polished_blackstone_bricks")
        );
        assert_eq!(fold("minecraft:polished_andesite_stairs", &all).as_deref(), Some("minecraft:andesite_stairs"));
        assert_eq!(fold("minecraft:polished_andesite_stairs", &[Variant::Mossy]), None);
    }
}
