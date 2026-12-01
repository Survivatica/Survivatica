use std::io::Read;
use std::path::Path;

use crate::{Compound, Error, List, Tag, mutf8, tag_id::*};

const MAX_DEPTH: usize = 512;

/// Upper bound on the size of decompressed NBT data, against decompression bombs.
const MAX_DECOMPRESSED: u64 = 1 << 30;

/// Upper bound on the buffer reserved before decompressing (it grows as needed).
const MAX_INITIAL_RESERVE: usize = 1 << 28;

/// Upper bound on the number of list items reserved before they are parsed.
const MAX_LIST_RESERVE: usize = 4096;

/// Read a file, transparently handling gzip/zlib compression.
/// Returns the root compound and its (usually empty) name.
pub fn read_file(path: impl AsRef<Path>) -> Result<(String, Compound), Error> {
    let raw = std::fs::read(path)?;
    from_bytes(&raw)
}

pub fn from_reader(mut r: impl Read) -> Result<(String, Compound), Error> {
    let mut raw = Vec::new();
    r.read_to_end(&mut raw)?;
    from_bytes(&raw)
}

/// Parse NBT bytes, decompressing them first when they are gzip or zlib data.
pub fn from_bytes(raw: &[u8]) -> Result<(String, Compound), Error> {
    let decompressed = decompress(raw, MAX_DECOMPRESSED)?;
    let data: &[u8] = decompressed.as_deref().unwrap_or(raw);
    let mut p = Parser { data, pos: 0 };
    let id = p.u8()?;
    if id != COMPOUND {
        return Err(Error::RootNotCompound(id));
    }
    let name = p.string()?;
    let root = p.compound(0)?;
    Ok((name, root))
}

/// Decompress gzip or zlib data, refusing to produce more than `limit` bytes.
/// Returns `None` when `raw` is not compressed.
pub(crate) fn decompress(raw: &[u8], limit: u64) -> Result<Option<Vec<u8>>, Error> {
    match raw {
        [0x1F, 0x8B, ..] => read_bounded(flate2::read::MultiGzDecoder::new(raw), raw.len(), limit).map(Some),
        [0x78, b, ..] if (u16::from(0x78u8) << 8 | u16::from(*b)) % 31 == 0 => {
            read_bounded(flate2::read::ZlibDecoder::new(raw), raw.len(), limit).map(Some)
        }
        _ => Ok(None),
    }
}

/// Read `decoder` to the end, failing once more than `limit` bytes come out.
fn read_bounded(decoder: impl Read, compressed_len: usize, limit: u64) -> Result<Vec<u8>, Error> {
    let mut out = Vec::with_capacity(compressed_len.saturating_mul(4).min(MAX_INITIAL_RESERVE));
    decoder.take(limit.saturating_add(1)).read_to_end(&mut out)?;
    if out.len() as u64 > limit {
        return Err(Error::DecompressedTooLarge(limit));
    }
    Ok(out)
}

/// Smallest encoded size of a payload of type `id`, or `None` for an invalid type.
fn min_payload_len(id: u8) -> Option<usize> {
    Some(match id {
        BYTE | COMPOUND => 1,
        SHORT | STRING => 2,
        INT | FLOAT | BYTE_ARRAY | INT_ARRAY | LONG_ARRAY => 4,
        LONG | DOUBLE => 8,
        LIST => 5,
        _ => return None,
    })
}

struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    #[inline]
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.pos.checked_add(n).ok_or(Error::Eof)?;
        let s = self.data.get(self.pos..end).ok_or(Error::Eof)?;
        self.pos = end;
        Ok(s)
    }

    #[inline]
    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        Ok(self.take(N)?.try_into().expect("length checked"))
    }

    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.array::<1>()?[0])
    }

    fn len(&mut self) -> Result<usize, Error> {
        let n = i32::from_be_bytes(self.array()?);
        usize::try_from(n).map_err(|_| Error::NegativeLength(n))
    }

    fn string(&mut self) -> Result<String, Error> {
        let n = u16::from_be_bytes(self.array()?) as usize;
        mutf8::decode(self.take(n)?).ok_or(Error::InvalidString)
    }

    fn compound(&mut self, depth: usize) -> Result<Compound, Error> {
        if depth > MAX_DEPTH {
            return Err(Error::TooDeep(MAX_DEPTH));
        }
        let mut c = Compound::new();
        loop {
            let id = self.u8()?;
            if id == END {
                return Ok(c);
            }
            let name = self.string()?;
            let tag = self.payload(id, depth + 1)?;
            c.insert(name, tag);
        }
    }

    fn payload(&mut self, id: u8, depth: usize) -> Result<Tag, Error> {
        // Lists nest through `payload` without going through `compound`.
        if depth > MAX_DEPTH {
            return Err(Error::TooDeep(MAX_DEPTH));
        }
        Ok(match id {
            BYTE => Tag::Byte(self.u8()? as i8),
            SHORT => Tag::Short(i16::from_be_bytes(self.array()?)),
            INT => Tag::Int(i32::from_be_bytes(self.array()?)),
            LONG => Tag::Long(i64::from_be_bytes(self.array()?)),
            FLOAT => Tag::Float(f32::from_be_bytes(self.array()?)),
            DOUBLE => Tag::Double(f64::from_be_bytes(self.array()?)),
            BYTE_ARRAY => {
                let n = self.len()?;
                Tag::ByteArray(self.take(n)?.iter().map(|&b| b as i8).collect())
            }
            STRING => Tag::String(self.string()?),
            LIST => {
                let element_type = self.u8()?;
                let n = self.len()?;
                if n == 0 {
                    return Ok(Tag::List(List { element_type, items: Vec::new() }));
                }
                let min_len = min_payload_len(element_type).ok_or(Error::InvalidTag(element_type))?;
                // Guard against absurd lengths before allocating.
                if n > (self.data.len() - self.pos) / min_len {
                    return Err(Error::Eof);
                }
                let mut items = Vec::with_capacity(n.min(MAX_LIST_RESERVE));
                for _ in 0..n {
                    items.push(self.payload(element_type, depth + 1)?);
                }
                Tag::List(List { element_type, items })
            }
            COMPOUND => Tag::Compound(self.compound(depth)?),
            INT_ARRAY => {
                let n = self.len()?;
                let bytes = self.take(n.checked_mul(4).ok_or(Error::Eof)?)?;
                Tag::IntArray(bytes.as_chunks::<4>().0.iter().map(|c| i32::from_be_bytes(*c)).collect())
            }
            LONG_ARRAY => {
                let n = self.len()?;
                let bytes = self.take(n.checked_mul(8).ok_or(Error::Eof)?)?;
                Tag::LongArray(bytes.as_chunks::<8>().0.iter().map(|c| i64::from_be_bytes(*c)).collect())
            }
            other => return Err(Error::InvalidTag(other)),
        })
    }
}
