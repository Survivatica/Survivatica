//! Smart block substitution: fewer block types to gather in survival.
//!
//! A [`Config`] of rules (manual choices, decorative variants, family
//! consolidation, rare blocks) is turned into a [`Plan`]: for each block type
//! of a schematic, what it becomes and which rule decided it. Substitutes
//! always keep the block's form (stairs stay stairs), transparency and light,
//! and functional blocks (containers, redstone...) are never touched
//! automatically. Applying the plan to block states is up to the caller
//! (`BlockCatalog::convert` keeps orientation and compatible properties).

pub mod class;
pub mod color;
pub mod family;
mod plan;
pub mod variants;

pub use class::{Class, Form};
pub use family::{Families, Family, FamilyId, Material, families};
pub use plan::{
    AIR, Colors, Config, FamilyRule, FamilyUsage, MaterialUsage, Note, Override, Plan, Preset, RareRule, Row, Rule,
    VariantRule, compute, preset, suggestions,
};
pub use variants::Variant;

#[cfg(test)]
mod tests;
