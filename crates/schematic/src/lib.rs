//! Litematica (`.litematic`) schematics: file model, I/O and a sparse
//! "structure" view used by the splitter and the viewer.
//!
//! Format notes (Litematica v6/v7, cross-checked against Litemapy):
//! * a region has a `Position` p and a signed `Size` s; its blocks span
//!   `min(p, p+s+1) ..= max(p, p+s-1)` in schematic coordinates;
//! * block index = `y*|sx*sz| + z*|sx| + x`, relative to the region's min corner;
//! * palette indices are packed with `max(2, ceil(log2(len)))` bits and may span
//!   two longs (see [`bits`]);
//! * TileEntities and Pending*Ticks store x/y/z relative to the min corner;
//! * Entities store `Pos` relative to the region's `Position` corner.

pub mod bits;
mod block;
mod bounds;
mod diff;
mod edit;
mod litematic;
mod structure;

pub use block::BlockState;
pub use bounds::BlockBox;
pub use diff::{DiffSummary, Extras, StructureDiff};
pub use edit::EditReport;
pub use litematic::{DEFAULT_SUB_VERSION, DEFAULT_VERSION, Litematic, MAX_REGION_VOLUME, Metadata, Region};
pub use structure::{COORD_LIMIT, OutputRegion, Placed, Structure};

pub use glam::{DVec3, IVec3, UVec3};
pub use litestudio_nbt as nbt;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Nbt(#[from] litestudio_nbt::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid schematic: {0}")]
    Format(String),
    #[error("overlapping regions disagree at {0}")]
    Overlap(IVec3),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
