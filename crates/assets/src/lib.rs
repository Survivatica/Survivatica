//! Real Minecraft resources (client jar, resource packs) turned into what the
//! viewer draws: baked block geometry with textures ([`bake_palette`]),
//! inventory-style icons ([`item_icon`], [`block_icon`]), plus finding or
//! downloading a Minecraft client ([`install`]).
//!
//! No Mojang asset is bundled: everything is read at run time from the
//! user's own installation or from a client jar downloaded from Mojang's
//! servers at the user's request.

mod bake;
mod blockstate;
mod error;
mod icon;
mod id;
pub mod install;
mod model;
mod packs;
mod texture;
mod tint;

pub use bake::bake_palette;
pub use error::AssetError;
pub use icon::{block_icon, item_icon};
pub use packs::ResourcePacks;

pub type Result<T, E = AssetError> = std::result::Result<T, E>;
