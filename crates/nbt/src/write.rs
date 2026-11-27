use std::io::Write;
use std::path::Path;

use crate::{Compound, Error, Tag, mutf8, tag_id::*};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Compression {
    None,
    #[default]
    Gzip,
    Zlib,
}

/// Serialize `root` (named `name`, usually "") with the given compression.
pub fn to_bytes(name: &str, root: &Compound, compression: Compression) -> Result<Vec<u8>, Error> {
    let mut raw = Vec::with_capacity(1 << 16);
    raw.push(COMPOUND);
    string(&mut raw, name);
    compound(&mut raw, root);
    Ok(match compression {
        Compression::None => raw,
        Compression::Gzip => {
            let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(&raw)?;
            e.finish()?
        }
        Compression::Zlib => {
            let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(&raw)?;
            e.finish()?
        }
    })
}

pub fn to_writer(mut w: impl Write, name: &str, root: &Compound, compression: Compression) -> Result<(), Error> {
    w.write_all(&to_bytes(name, root, compression)?)?;
    Ok(())
}

/// Write atomically: to a temporary file next to `path`, then rename.
pub fn write_file(path: impl AsRef<Path>, root: &Compound, compression: Compression) -> Result<(), Error> {
    let path = path.as_ref();
    let bytes = to_bytes("", root, compression)?;
    let tmp = path.with_extension("tmp-nbt");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn string(out: &mut Vec<u8>, s: &str) {
    let len = mutf8::encoded_len(s);
    let len = u16::try_from(len).expect("NBT strings are limited to 65535 bytes");
    out.extend_from_slice(&len.to_be_bytes());
    mutf8::encode(s, out);
}

fn len(out: &mut Vec<u8>, n: usize) {
    let n = i32::try_from(n).expect("NBT arrays are limited to i32::MAX elements");
    out.extend_from_slice(&n.to_be_bytes());
}

fn compound(out: &mut Vec<u8>, c: &Compound) {
    for (k, v) in c {
        out.push(v.id());
        string(out, k);
        payload(out, v);
    }
    out.push(END);
}

fn payload(out: &mut Vec<u8>, tag: &Tag) {
    match tag {
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::ByteArray(v) => {
            len(out, v.len());
            out.extend(v.iter().map(|&b| b as u8));
        }
        Tag::String(s) => string(out, s),
        Tag::List(l) => {
            let element_type = l.items.first().map_or(l.element_type, Tag::id);
            out.push(element_type);
            len(out, l.items.len());
            for item in &l.items {
                debug_assert_eq!(item.id(), element_type, "heterogeneous NBT list");
                payload(out, item);
            }
        }
        Tag::Compound(c) => compound(out, c),
        Tag::IntArray(v) => {
            len(out, v.len());
            out.reserve(v.len() * 4);
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
        Tag::LongArray(v) => {
            len(out, v.len());
            out.reserve(v.len() * 8);
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
    }
}
