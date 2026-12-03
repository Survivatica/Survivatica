//! **Read-only** access to a Minecraft Java Edition world save, to follow the
//! progress of a build while the game is running.
//!
//! The game may be writing to the very files we read, so this crate follows
//! strict rules:
//!
//! * files are only ever opened with [`std::fs::File::open`]: read access,
//!   and on Windows the default share mode (read | write | delete), so the
//!   game can keep writing, extending and replacing its files while we read;
//! * nothing is ever created, written, renamed, locked or deleted in the
//!   world folder — in particular `session.lock` is never touched;
//! * no memory mapping: files are read into memory and closed at once;
//! * the game writes a chunk to fresh sectors before switching the header to
//!   it, so a reader can see a header pointing to sectors that are being
//!   reused: every chunk is validated (length, compression, NBT, position)
//!   and read again a little later when it does not check out.
//!
//! What is on disk lags behind the game: a modified chunk is saved within
//! about 10 seconds, everything is saved when the singleplayer pause menu
//! opens, every 5 minutes, on `/save-all` and on quit.

mod area;
mod chunk;
mod level;
pub mod litematica;
mod lz4block;
mod region;

pub use area::{AreaReader, ReadReport};
pub use chunk::{ChunkData, Section, parse_chunk};
pub use level::{Dimension, PlayerPos, SaveEntry, World, find_saves, game_dirs, is_world_dir, play_ticks};
pub use region::{ChunkSlot, RegionHeader, read_chunk_nbt, read_header, region_file};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Nbt(#[from] litestudio_nbt::Error),
    /// Data that does not check out, probably being written right now:
    /// reading it again a little later usually works.
    #[error("inconsistent data ({0}), probably being saved")]
    Torn(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Format(String),
}

impl Error {
    /// Worth trying again after a short pause.
    pub fn is_transient(&self) -> bool {
        matches!(self, Error::Torn(_) | Error::Nbt(_))
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests;
#[cfg(any(test, feature = "test-util"))]
pub mod testutil;
