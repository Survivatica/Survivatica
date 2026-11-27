use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use serde::Deserialize;

use crate::strip_ns;

pub(crate) const EMBEDDED: &str = include_str!("../data/minecraft_1.21.11.json");

#[derive(Deserialize)]
struct DataFile {
    minecraft_version: String,
    items: HashMap<String, u32>,
    blocks: Vec<String>,
}

/// Max stack size of every vanilla item, for one Minecraft version.
#[derive(Debug)]
pub struct StackSizes {
    minecraft_version: String,
    items: HashMap<String, u32>,
    blocks: HashSet<String>,
    default: u32,
}

impl StackSizes {
    /// Data embedded in the binary (Minecraft 1.21.11), parsed once.
    pub fn embedded() -> &'static StackSizes {
        static CELL: OnceLock<StackSizes> = OnceLock::new();
        CELL.get_or_init(|| Self::from_json(EMBEDDED).expect("embedded minecraft data is valid"))
    }

    /// Parse a file produced by `update_minecraft_data.py`.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let d: DataFile = serde_json::from_str(json)?;
        Ok(Self {
            minecraft_version: d.minecraft_version,
            items: d.items,
            blocks: d.blocks.into_iter().collect(),
            default: 64,
        })
    }

    pub fn minecraft_version(&self) -> &str {
        &self.minecraft_version
    }

    pub fn known_item(&self, item_id: &str) -> bool {
        self.items.contains_key(strip_ns(item_id))
    }

    /// Block names (without namespace) of this Minecraft version.
    pub fn blocks(&self) -> impl Iterator<Item = &str> {
        self.blocks.iter().map(String::as_str)
    }

    /// Max stack size; unknown (modded / newer) items are assumed to stack by 64.
    pub fn get_max_stack_size(&self, item_id: &str) -> u32 {
        self.items.get(strip_ns(item_id)).copied().unwrap_or(self.default)
    }
}
