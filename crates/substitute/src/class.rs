//! Which blocks may stand in for each other: same form (stairs stay stairs),
//! same transparency and lighting, and never a functional block.

use litestudio_materials::{BlockCatalog, Tool};

/// Geometric form of a block. Substitutes always keep the form, so a
/// replacement never changes the silhouette of the build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Form {
    /// Opaque full block (stone, planks, wool, glowstone...).
    Cube,
    /// Opaque full block with an axis (logs, pillars, basalt, hay...).
    Pillar,
    /// See-through full block (glass, ice, copper grate...).
    ClearCube,
    Leaves,
    Stairs,
    Slab,
    Wall,
    Fence,
    FenceGate,
    Pane,
    Carpet,
    Door,
    Trapdoor,
    Button,
    PressurePlate,
    Sign,
    WallSign,
    HangingSign,
    WallHangingSign,
    Bed,
    Candle,
    /// Anything else (plants, torches, redstone, containers...): never
    /// substituted automatically.
    Other,
}

impl Form {
    pub fn label(self) -> &'static str {
        match self {
            Form::Cube => "bloc plein",
            Form::Pillar => "bûche / pilier",
            Form::ClearCube => "bloc transparent",
            Form::Leaves => "feuillage",
            Form::Stairs => "escalier",
            Form::Slab => "dalle",
            Form::Wall => "muret",
            Form::Fence => "barrière",
            Form::FenceGate => "portillon",
            Form::Pane => "vitre",
            Form::Carpet => "tapis",
            Form::Door => "porte",
            Form::Trapdoor => "trappe",
            Form::Button => "bouton",
            Form::PressurePlate => "plaque de pression",
            Form::Sign => "panneau",
            Form::WallSign => "panneau mural",
            Form::HangingSign => "panneau suspendu",
            Form::WallHangingSign => "panneau suspendu mural",
            Form::Bed => "lit",
            Form::Candle => "bougie",
            Form::Other => "bloc spécial",
        }
    }
}

/// Suffix → form, longest suffixes first.
const SUFFIXES: &[(&str, Form)] = &[
    ("_wall_hanging_sign", Form::WallHangingSign),
    ("_hanging_sign", Form::HangingSign),
    ("_wall_sign", Form::WallSign),
    ("_sign", Form::Sign),
    ("_stairs", Form::Stairs),
    ("_slab", Form::Slab),
    ("_wall", Form::Wall),
    ("_fence_gate", Form::FenceGate),
    ("_fence", Form::Fence),
    ("_trapdoor", Form::Trapdoor),
    ("_door", Form::Door),
    ("_button", Form::Button),
    ("_pressure_plate", Form::PressurePlate),
    ("_pane", Form::Pane),
    ("_carpet", Form::Carpet),
    ("_leaves", Form::Leaves),
    ("_bed", Form::Bed),
    ("candle", Form::Candle),
];

/// Blocks with a function (containers, redstone, workstations...) or that
/// cannot be obtained in survival: never replaced automatically and never
/// used as a substitute.
const FUNCTIONAL: &[&str] = &[
    "barrel",
    "furnace",
    "blast_furnace",
    "smoker",
    "crafting_table",
    "cartography_table",
    "fletching_table",
    "smithing_table",
    "loom",
    "dispenser",
    "dropper",
    "observer",
    "piston",
    "sticky_piston",
    "note_block",
    "jukebox",
    "tnt",
    "redstone_block",
    "redstone_lamp",
    "target",
    "command_block",
    "chain_command_block",
    "repeating_command_block",
    "structure_block",
    "jigsaw",
    "test_block",
    "test_instance_block",
    "respawn_anchor",
    "beehive",
    "bee_nest",
    "crafter",
    "chiseled_bookshelf",
    "sculk_catalyst",
    "trial_spawner",
    "vault",
    "spawner",
    "beacon",
    "budding_amethyst",
    "reinforced_deepslate",
    "bedrock",
    "end_portal_frame",
    "barrier",
    "light",
    "structure_void",
    "chorus_flower",
    "chorus_plant",
    "frosted_ice",
    "petrified_oak_slab",
    "lodestone",
    "conduit",
    "dragon_egg",
    "decorated_pot",
    "creaking_heart",
    "enchanting_table",
    "ender_chest",
    "farmland",
    "dirt_path",
    "iron_door",
    "iron_trapdoor",
];

/// Blocks that fall: only ever replaced by blocks that fall too.
const GRAVITY: &[&str] = &[
    "sand",
    "red_sand",
    "suspicious_sand",
    "gravel",
    "suspicious_gravel",
    "anvil",
    "chipped_anvil",
    "damaged_anvil",
    "scaffolding",
    "pointed_dripstone",
];

/// Name of a vanilla block id (`minecraft:stone`, or a bare `stone`); None
/// for other namespaces (`mymod:stone` is not vanilla stone).
pub(crate) fn vanilla_name(id: &str) -> Option<&str> {
    match id.split_once(':') {
        Some(("minecraft", n)) => Some(n),
        Some(_) => None,
        None => Some(id),
    }
}

/// Functional, unobtainable or fragile (coral dies out of water) blocks.
/// Blocks of other namespaces (mods) are unknown, so treated as functional.
pub fn is_functional(id: &str) -> bool {
    let Some(n) = vanilla_name(id) else { return true };
    FUNCTIONAL.contains(&n)
        || n.starts_with("infested_")
        || n.contains("shulker_box")
        || n.contains("coral")
        || n.ends_with("command_block")
        || n.ends_with("_banner")
}

pub fn has_gravity(id: &str) -> bool {
    let Some(n) = vanilla_name(id) else { return false };
    GRAVITY.contains(&n) || n.ends_with("_concrete_powder")
}

/// Extra colour distance between blocks of different matter (wood, stone,
/// earth, wool...): a plank is only replaced by dirt when nothing else fits.
pub const OTHER_MATTER_PENALTY: f32 = 0.1;

/// What a block must share with its substitute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Class {
    pub form: Form,
    /// Tool that mines it: stands for the matter (wood, stone, earth, wool).
    pub tool: Tool,
    /// Emits light: a lamp is only replaced by another lamp.
    pub light: bool,
    pub gravity: bool,
    pub functional: bool,
}

impl Class {
    /// Class of a block id. Blocks outside the `minecraft` namespace (mods)
    /// are unknown: functional, of form `Other`, never replaced or used.
    pub fn of(id: &str) -> Self {
        let n = vanilla_name(id);
        let def = n.and_then(|n| BlockCatalog::embedded().get(n));
        let traits = def.map(|d| d.traits).unwrap_or_default();
        let functional = def.is_none() || is_functional(id);
        let form = match n {
            None => Form::Other,
            Some(n) => {
                SUFFIXES.iter().find(|(s, _)| n.ends_with(s)).map(|&(_, f)| f).unwrap_or(if traits.is_opaque_cube() {
                    if def.is_some_and(|d| d.properties.iter().any(|p| p.name == "axis")) {
                        Form::Pillar
                    } else {
                        Form::Cube
                    }
                } else if traits.is_clear_cube() {
                    Form::ClearCube
                } else {
                    Form::Other
                })
            }
        };
        Self { form, tool: traits.tool, light: traits.emit_light > 0, gravity: has_gravity(id), functional }
    }

    /// May be replaced automatically.
    pub fn substitutable(&self) -> bool {
        !self.functional && self.form != Form::Other
    }

    /// Added to the colour distance when `other` is made of another matter.
    pub fn penalty(&self, other: &Class) -> f32 {
        if self.tool == other.tool { 0.0 } else { OTHER_MATTER_PENALTY }
    }

    /// `other` may replace a block of this class.
    pub fn accepts(&self, other: &Class) -> bool {
        other.substitutable()
            && self.form == other.form
            && self.light == other.light
            // A block that falls would collapse where the original held.
            && (self.gravity || !other.gravity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms() {
        assert_eq!(Class::of("minecraft:stone").form, Form::Cube);
        assert_eq!(Class::of("minecraft:oak_log").form, Form::Pillar);
        assert_eq!(Class::of("minecraft:quartz_pillar").form, Form::Pillar);
        assert_eq!(Class::of("minecraft:glass").form, Form::ClearCube);
        assert_eq!(Class::of("minecraft:oak_wall_sign").form, Form::WallSign);
        assert_eq!(Class::of("minecraft:cobblestone_wall").form, Form::Wall);
        assert_eq!(Class::of("minecraft:white_stained_glass_pane").form, Form::Pane);
        assert_eq!(Class::of("minecraft:moss_carpet").form, Form::Carpet);
        assert_eq!(Class::of("minecraft:pale_moss_carpet").form, Form::Carpet);
        assert_eq!(Class::of("minecraft:candle").form, Form::Candle);
        assert_eq!(Class::of("minecraft:torch").form, Form::Other);
        assert_eq!(Class::of("minecraft:oak_fence_gate").form, Form::FenceGate);
    }

    #[test]
    fn compatibility() {
        let stone = Class::of("stone");
        assert!(stone.accepts(&Class::of("white_wool")));
        assert!(!stone.accepts(&Class::of("glowstone")), "light");
        assert!(!stone.accepts(&Class::of("sand")), "gravity");
        assert!(Class::of("sand").accepts(&Class::of("stone")));
        assert!(!stone.accepts(&Class::of("barrel")), "functional");
        assert!(!Class::of("chest").substitutable());
        assert!(!Class::of("mymod:thing").substitutable());
        assert!(!stone.accepts(&Class::of("glass")));
        assert!(!Class::of("oak_stairs").accepts(&Class::of("oak_slab")));
        assert!(!Class::of("oak_log").accepts(&Class::of("podzol")), "pillar vs cube");
        assert!(stone.penalty(&Class::of("dirt")) > 0.0);
        assert_eq!(stone.penalty(&Class::of("andesite")), 0.0);
        assert!(Class::of("minecraft:stone").substitutable(), "explicit vanilla namespace");
    }

    #[test]
    fn other_namespaces_are_unknown() {
        let modded = Class::of("mymod:stone");
        assert!(modded.functional && !modded.substitutable());
        assert_eq!(modded.form, Form::Other);
        assert!(!Class::of("stone").accepts(&modded), "never a substitute");
        assert!(!Class::of("mymod:oak_stairs").substitutable());
        assert!(is_functional("mymod:stone"));
        assert!(!has_gravity("mymod:sand"));
        assert!(has_gravity("minecraft:sand"));
    }
}
