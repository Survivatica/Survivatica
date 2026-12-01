use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Compound, Error, Tag, mutf8, tag_id::*};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Compression {
    None,
    #[default]
    Gzip,
    Zlib,
}

/// Serialize `root` (named `name`, usually "") with the given compression.
///
/// Fails, without panicking, on data NBT cannot represent: strings longer than
/// 65535 encoded bytes, arrays or lists longer than `i32::MAX`, and lists
/// mixing tag types.
pub fn to_bytes(name: &str, root: &Compound, compression: Compression) -> Result<Vec<u8>, Error> {
    let mut raw = Vec::with_capacity(1 << 16);
    raw.push(COMPOUND);
    string(&mut raw, name)?;
    compound(&mut raw, root)?;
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

/// Write atomically: to a temporary file next to `path`, synced to disk, then
/// renamed over `path`.
pub fn write_file(path: impl AsRef<Path>, root: &Compound, compression: Compression) -> Result<(), Error> {
    let path = path.as_ref();
    let bytes = to_bytes("", root, compression)?;
    let tmp = temp_path(path);
    let written = write_synced(&tmp, &bytes).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(written?)
}

/// A temporary file name next to `path`, unique per process and per call.
fn temp_path(path: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    path.with_extension(format!("tmp-nbt-{}-{n}", std::process::id()))
}

fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn string(out: &mut Vec<u8>, s: &str) -> Result<(), Error> {
    let len = mutf8::encoded_len(s);
    let len = u16::try_from(len).map_err(|_| Error::StringTooLong(len))?;
    out.extend_from_slice(&len.to_be_bytes());
    mutf8::encode(s, out);
    Ok(())
}

/// Write an array or list length, which NBT stores as an `i32`.
pub(crate) fn len(out: &mut Vec<u8>, n: usize) -> Result<(), Error> {
    let n = i32::try_from(n).map_err(|_| Error::ArrayTooLong(n))?;
    out.extend_from_slice(&n.to_be_bytes());
    Ok(())
}

fn compound(out: &mut Vec<u8>, c: &Compound) -> Result<(), Error> {
    for (k, v) in c {
        out.push(v.id());
        string(out, k)?;
        payload(out, v)?;
    }
    out.push(END);
    Ok(())
}

fn payload(out: &mut Vec<u8>, tag: &Tag) -> Result<(), Error> {
    match tag {
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::ByteArray(v) => {
            len(out, v.len())?;
            out.extend(v.iter().map(|&b| b as u8));
        }
        Tag::String(s) => string(out, s)?,
        Tag::List(l) => {
            let element_type = l.items.first().map_or(l.element_type, Tag::id);
            out.push(element_type);
            len(out, l.items.len())?;
            for item in &l.items {
                if item.id() != element_type {
                    return Err(Error::HeterogeneousList { expected: element_type, found: item.id() });
                }
                payload(out, item)?;
            }
        }
        Tag::Compound(c) => compound(out, c)?,
        Tag::IntArray(v) => {
            len(out, v.len())?;
            out.reserve(v.len() * 4);
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
        Tag::LongArray(v) => {
            len(out, v.len())?;
            out.reserve(v.len() * 8);
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
    }
    Ok(())
}
