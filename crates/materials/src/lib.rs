//! Materials: which items a block state costs, and how many fit in a slot.
//!
//! Three independent pieces, so the data source can evolve without touching
//! the partitioning algorithm:
//! * [`StackSizes`] — `get_max_stack_size(item_id)`, loaded from a JSON file
//!   generated from PrismarineJS/minecraft-data (`tools/update_minecraft_data.py`),
//!   embedded at compile time;
//! * [`BlockItemResolver`] — block state → items a survival player must place;
//! * [`MaterialTable`] — per-palette contributions, histograms and slot counts;
//! * [`BlockCatalog`] — every block with its properties, to pick and convert blocks.

mod catalog;
mod resolver;
mod stack;
mod table;

pub use catalog::{BlockCatalog, BlockDef, BlockTraits, PropertyDef, Tool};
pub use resolver::{BlockItemResolver, FluidPolicy};
pub use stack::StackSizes;
pub use table::{MaterialLine, MaterialTable};

/// 64 shulker boxes × 27 slots.
pub const SHULKER_CAPACITY_SLOTS: u32 = 64 * 27;

/// Slots needed for `quantity` items stacking by `stack_size`.
pub fn slots_for(quantity: u64, stack_size: u32) -> u64 {
    quantity.div_ceil(u64::from(stack_size.max(1)))
}

pub(crate) fn strip_ns(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, n)| n)
}
