//! Every vanilla block with its properties, possible values and defaults, for
//! picking replacement blocks and converting states between blocks.

use std::sync::OnceLock;

use litestudio_schematic::BlockState;
use serde::Deserialize;

use crate::strip_ns;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyDef {
    pub name: String,
    pub values: Vec<String>,
    pub default: String,
}

/// Physical traits of a block, to tell which blocks can stand in for each other.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlockTraits {
    /// Light absorbed, 0–15: 15 for opaque full blocks (stone, wool, glowstone...).
    pub filter_light: u8,
    /// Light emitted, 0–15 (default state).
    pub emit_light: u8,
    /// See-through (glass, leaves, plants...).
    pub transparent: bool,
    /// Every state collides as a full cube.
    pub full_collision: bool,
    /// Tool that mines it best: tells wood, stone, earth and wool apart.
    pub tool: Tool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Tool {
    #[default]
    None,
    Axe,
    Pickaxe,
    Shovel,
    Hoe,
    Shears,
}

impl BlockTraits {
    /// Opaque full cube (stone, planks, wool, glowstone...).
    pub fn is_opaque_cube(&self) -> bool {
        self.filter_light == 15
    }

    /// See-through full cube (glass, ice, leaves...).
    pub fn is_clear_cube(&self) -> bool {
        self.transparent && self.full_collision
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockDef {
    /// Name without namespace, e.g. `oak_stairs`.
    pub name: String,
    pub properties: Vec<PropertyDef>,
    pub traits: BlockTraits,
}

impl BlockDef {
    pub fn id(&self) -> String {
        format!("minecraft:{}", self.name)
    }

    /// The default state of this block.
    pub fn default_state(&self) -> BlockState {
        BlockState::new(&self.id(), self.properties.iter().map(|p| (p.name.as_str(), p.default.as_str())))
    }
}

/// All blocks of one Minecraft version, sorted by name.
#[derive(Debug)]
pub struct BlockCatalog {
    blocks: Vec<BlockDef>,
}

#[derive(Deserialize)]
struct DataFile {
    #[serde(default)]
    block_states: std::collections::BTreeMap<String, Vec<(String, Vec<String>, String)>>,
    /// `[filter_light, emit_light, transparent, full_collision, tool]`
    #[serde(default)]
    block_traits: std::collections::HashMap<String, [u8; 5]>,
}

impl BlockCatalog {
    /// Catalog embedded in the binary (same data file as [`crate::StackSizes`]).
    pub fn embedded() -> &'static BlockCatalog {
        static CELL: OnceLock<BlockCatalog> = OnceLock::new();
        CELL.get_or_init(|| Self::from_json(crate::stack::EMBEDDED).expect("embedded minecraft data is valid"))
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let d: DataFile = serde_json::from_str(json)?;
        let blocks = d
            .block_states
            .into_iter()
            .map(|(name, props)| BlockDef {
                traits: d.block_traits.get(&name).map_or_else(BlockTraits::default, |t| BlockTraits {
                    filter_light: t[0],
                    emit_light: t[1],
                    transparent: t[2] != 0,
                    full_collision: t[3] != 0,
                    tool: match t[4] {
                        1 => Tool::Axe,
                        2 => Tool::Pickaxe,
                        3 => Tool::Shovel,
                        4 => Tool::Hoe,
                        5 => Tool::Shears,
                        _ => Tool::None,
                    },
                }),
                name,
                properties: props
                    .into_iter()
                    .map(|(name, values, default)| PropertyDef { name, values, default })
                    .collect(),
            })
            .collect();
        Ok(Self { blocks })
    }

    pub fn blocks(&self) -> &[BlockDef] {
        &self.blocks
    }

    pub fn get(&self, id: &str) -> Option<&BlockDef> {
        let name = strip_ns(id);
        self.blocks.binary_search_by(|b| b.name.as_str().cmp(name)).ok().map(|i| &self.blocks[i])
    }

    /// `state` turned into block `target`, keeping everything that can be
    /// kept: properties the target also has keep their value when it is valid
    /// there (orientation, half, slab type, axis, power, waterlogging... so
    /// `oak_stairs[facing=east]` → `spruce_stairs[facing=east]`), equivalent
    /// values are translated (a fence's `north=true` becomes a wall's
    /// `north=low`), the rest takes the target's defaults. Unknown targets
    /// (modded) keep all properties.
    pub fn convert(&self, state: &BlockState, target: &str) -> BlockState {
        let target_id = if target.contains(':') { target.to_owned() } else { format!("minecraft:{target}") };
        match self.get(&target_id) {
            None => BlockState::new(&target_id, state.properties()),
            Some(def) => {
                let props = def.properties.iter().map(|p| {
                    let valid = |v: &str| p.values.iter().any(|x| x == v);
                    let value = state
                        .prop(&p.name)
                        .and_then(|v| {
                            if valid(v) {
                                return Some(v);
                            }
                            // Connection values: fences/panes use booleans, walls low/tall/none.
                            let equivalent = match v {
                                "true" => "low",
                                "low" | "tall" => "true",
                                "false" => "none",
                                "none" => "false",
                                _ => return None,
                            };
                            valid(equivalent).then_some(equivalent)
                        })
                        .unwrap_or(&p.default);
                    (p.name.as_str(), value)
                });
                BlockState::new(&target_id, props)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_properties_and_defaults() {
        let c = BlockCatalog::embedded();
        assert!(c.blocks().len() > 1000);
        let stairs = c.get("minecraft:oak_stairs").unwrap();
        let facing = stairs.properties.iter().find(|p| p.name == "facing").unwrap();
        assert_eq!(facing.default, "north");
        assert_eq!(stairs.default_state().prop("half"), Some("bottom"));
        assert!(c.get("stone").unwrap().properties.is_empty());
    }

    #[test]
    fn catalog_has_traits() {
        let c = BlockCatalog::embedded();
        assert!(c.get("stone").unwrap().traits.is_opaque_cube());
        assert!(c.get("glass").unwrap().traits.is_clear_cube());
        assert!(!c.get("oak_stairs").unwrap().traits.is_opaque_cube());
        assert_eq!(c.get("glowstone").unwrap().traits.emit_light, 15);
        assert_eq!(c.get("oak_log").unwrap().traits.tool, Tool::Axe);
        assert_eq!(c.get("iron_ore").unwrap().traits.tool, Tool::Pickaxe);
        assert_eq!(c.get("podzol").unwrap().traits.tool, Tool::Shovel);
        assert_eq!(c.get("white_wool").unwrap().traits.tool, Tool::Shears);
    }

    #[test]
    fn convert_keeps_compatible_properties() {
        let c = BlockCatalog::embedded();
        let s = BlockState::new(
            "oak_stairs",
            [("facing", "east"), ("half", "top"), ("shape", "straight"), ("waterlogged", "false")],
        );
        let spruce = c.convert(&s, "spruce_stairs");
        assert_eq!(
            spruce.to_string(),
            "minecraft:spruce_stairs[facing=east,half=top,shape=straight,waterlogged=false]"
        );
        // stairs -> slab: `half` is not a slab property, `type` takes its default.
        let slab = c.convert(&s, "minecraft:oak_slab");
        assert_eq!(slab.to_string(), "minecraft:oak_slab[type=bottom,waterlogged=false]");
        // stone -> stairs: all defaults.
        assert_eq!(c.convert(&BlockState::simple("stone"), "oak_stairs"), c.get("oak_stairs").unwrap().default_state());
        // anything -> stone: no properties.
        assert_eq!(c.convert(&s, "stone"), BlockState::simple("stone"));
        // redstone state and orientation survive.
        let door = BlockState::new(
            "oak_door",
            [("facing", "west"), ("half", "upper"), ("hinge", "right"), ("open", "true"), ("powered", "true")],
        );
        assert_eq!(
            c.convert(&door, "spruce_door").to_string(),
            "minecraft:spruce_door[facing=west,half=upper,hinge=right,open=true,powered=true]"
        );
        // fence -> wall keeps the connections.
        let fence = BlockState::new(
            "oak_fence",
            [("east", "true"), ("north", "false"), ("south", "true"), ("waterlogged", "false"), ("west", "false")],
        );
        let wall = c.convert(&fence, "cobblestone_wall");
        assert_eq!(
            (wall.prop("east"), wall.prop("north"), wall.prop("south")),
            (Some("low"), Some("none"), Some("low"))
        );
    }
}
