//! Minimal, fast reader/writer for Minecraft's Named Binary Tag format.
//!
//! * Big-endian Java edition NBT, optionally gzip- or zlib-compressed.
//! * Compounds keep insertion order (`IndexMap`), so files round-trip byte-for-byte
//!   in structure.
//! * Strings use Java's "modified UTF-8"; plain UTF-8 is accepted and produced
//!   whenever it is equivalent (no NUL, no supplementary characters).
//! * Parsing works on an in-memory slice: large `LongArray`s (Litematica block
//!   data) are decoded with `chunks_exact` and no per-element bounds checks.

mod mutf8;
mod read;
mod write;

use indexmap::IndexMap;

pub use read::{from_bytes, from_reader, read_file};
pub use write::{Compression, to_bytes, to_writer, write_file};

/// An NBT compound: ordered map from name to tag.
pub type Compound = IndexMap<String, Tag>;

#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    List(List),
    Compound(Compound),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

/// A homogeneous list. The element type is kept so empty lists round-trip.
#[derive(Debug, Clone, PartialEq)]
pub struct List {
    pub element_type: u8,
    pub items: Vec<Tag>,
}

impl List {
    pub fn new(element_type: u8) -> Self {
        Self { element_type, items: Vec::new() }
    }

    pub fn of_compounds(items: impl IntoIterator<Item = Compound>) -> Self {
        Self { element_type: tag_id::COMPOUND, items: items.into_iter().map(Tag::Compound).collect() }
    }

    /// Iterate over the compounds of the list, skipping other tag types.
    pub fn compounds(&self) -> impl Iterator<Item = &Compound> {
        self.items.iter().filter_map(Tag::as_compound)
    }
}

pub mod tag_id {
    pub const END: u8 = 0;
    pub const BYTE: u8 = 1;
    pub const SHORT: u8 = 2;
    pub const INT: u8 = 3;
    pub const LONG: u8 = 4;
    pub const FLOAT: u8 = 5;
    pub const DOUBLE: u8 = 6;
    pub const BYTE_ARRAY: u8 = 7;
    pub const STRING: u8 = 8;
    pub const LIST: u8 = 9;
    pub const COMPOUND: u8 = 10;
    pub const INT_ARRAY: u8 = 11;
    pub const LONG_ARRAY: u8 = 12;
}

impl Tag {
    pub fn id(&self) -> u8 {
        use tag_id::*;
        match self {
            Tag::Byte(_) => BYTE,
            Tag::Short(_) => SHORT,
            Tag::Int(_) => INT,
            Tag::Long(_) => LONG,
            Tag::Float(_) => FLOAT,
            Tag::Double(_) => DOUBLE,
            Tag::ByteArray(_) => BYTE_ARRAY,
            Tag::String(_) => STRING,
            Tag::List(_) => LIST,
            Tag::Compound(_) => COMPOUND,
            Tag::IntArray(_) => INT_ARRAY,
            Tag::LongArray(_) => LONG_ARRAY,
        }
    }

    /// Any integer tag widened to i64 (Minecraft is lax about Int vs Short vs Byte).
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Tag::Byte(v) => Some(v.into()),
            Tag::Short(v) => Some(v.into()),
            Tag::Int(v) => Some(v.into()),
            Tag::Long(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Tag::Float(v) => Some(v.into()),
            Tag::Double(v) => Some(v),
            _ => self.as_i64().map(|v| v as f64),
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Tag::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_compound(&self) -> Option<&Compound> {
        match self {
            Tag::Compound(c) => Some(c),
            _ => None,
        }
    }

    pub fn as_compound_mut(&mut self) -> Option<&mut Compound> {
        match self {
            Tag::Compound(c) => Some(c),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&List> {
        match self {
            Tag::List(l) => Some(l),
            _ => None,
        }
    }
}

/// Typed accessors with descriptive errors, for reading structured formats.
pub trait CompoundExt {
    fn req(&self, key: &str) -> Result<&Tag, Error>;
    fn int(&self, key: &str) -> Result<i64, Error>;
    fn float(&self, key: &str) -> Result<f64, Error>;
    fn string(&self, key: &str) -> Result<&str, Error>;
    fn compound(&self, key: &str) -> Result<&Compound, Error>;
    fn list(&self, key: &str) -> Result<&List, Error>;
    fn long_array(&self, key: &str) -> Result<&[i64], Error>;
}

impl CompoundExt for Compound {
    fn req(&self, key: &str) -> Result<&Tag, Error> {
        self.get(key).ok_or_else(|| Error::MissingKey(key.to_owned()))
    }
    fn int(&self, key: &str) -> Result<i64, Error> {
        self.req(key)?.as_i64().ok_or_else(|| Error::WrongType(key.to_owned(), "integer"))
    }
    fn float(&self, key: &str) -> Result<f64, Error> {
        self.req(key)?.as_f64().ok_or_else(|| Error::WrongType(key.to_owned(), "number"))
    }
    fn string(&self, key: &str) -> Result<&str, Error> {
        self.req(key)?.as_str().ok_or_else(|| Error::WrongType(key.to_owned(), "string"))
    }
    fn compound(&self, key: &str) -> Result<&Compound, Error> {
        self.req(key)?.as_compound().ok_or_else(|| Error::WrongType(key.to_owned(), "compound"))
    }
    fn list(&self, key: &str) -> Result<&List, Error> {
        self.req(key)?.as_list().ok_or_else(|| Error::WrongType(key.to_owned(), "list"))
    }
    fn long_array(&self, key: &str) -> Result<&[i64], Error> {
        match self.req(key)? {
            Tag::LongArray(v) => Ok(v),
            _ => Err(Error::WrongType(key.to_owned(), "long array")),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("unexpected end of data")]
    Eof,
    #[error("invalid tag type {0}")]
    InvalidTag(u8),
    #[error("negative length {0}")]
    NegativeLength(i32),
    #[error("root tag must be a compound (got type {0})")]
    RootNotCompound(u8),
    #[error("nesting deeper than {0} levels")]
    TooDeep(usize),
    #[error("invalid string encoding")]
    InvalidString,
    #[error("decompressed data exceeds {0} bytes")]
    DecompressedTooLarge(u64),
    #[error("string of {0} bytes exceeds the NBT limit of 65535 bytes")]
    StringTooLong(usize),
    #[error("array or list of {0} elements exceeds the NBT limit of 2147483647")]
    ArrayTooLong(usize),
    #[error("list of type {expected} contains a tag of type {found}")]
    HeterogeneousList { expected: u8, found: u8 },
    #[error("missing key `{0}`")]
    MissingKey(String),
    #[error("key `{0}` is not a {1}")]
    WrongType(String, &'static str),
}

#[cfg(test)]
mod tests;
