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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockDef {
    /// Name without namespace, e.g. `oak_stairs`.
    pub name: String,
    pub properties: Vec<PropertyDef>,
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

    /// `state` turned into block `target`: properties the target also has keep
    /// their value when it is valid there (so `oak_stairs[facing=east]` →
    /// `spruce_stairs[facing=east]`), the others take the target's defaults.
    /// Unknown targets (modded) keep all properties.
    pub fn convert(&self, state: &BlockState, target: &str) -> BlockState {
        let target_id = if target.contains(':') { target.to_owned() } else { format!("minecraft:{target}") };
        match self.get(&target_id) {
            None => BlockState::new(&target_id, state.properties()),
            Some(def) => {
                let props = def.properties.iter().map(|p| {
                    let value = state.prop(&p.name).filter(|v| p.values.iter().any(|x| x == v)).unwrap_or(&p.default);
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
    }
}
