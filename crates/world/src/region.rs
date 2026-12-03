//! Anvil region files (`r.<x>.<z>.mca`): an 8 KiB header (where each of the
//! 32×32 chunks is, and when it was last saved), then the chunks, each in
//! whole 4 KiB sectors.
//!
//! Only [`File::open`] is used: read access, default share mode.

use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use litestudio_nbt::Compound;

use crate::{Error, Result, lz4block};

const SECTOR: u64 = 4096;
const HEADER: usize = 8192;
/// A chunk larger than this is not plausible (the game moves chunks of
/// 1 MiB or more to external `.mcc` files).
const MAX_CHUNK_BYTES: u64 = 255 * SECTOR;
/// Upper bound for an external `.mcc` chunk file.
const MAX_EXTERNAL_BYTES: u64 = 256 << 20;

/// Where a chunk is in its region file, and when it was last saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct ChunkSlot {
    /// First sector (the header takes sectors 0 and 1).
    pub offset: u32,
    pub sectors: u8,
    /// Last save, in seconds since the Unix epoch.
    pub timestamp: u32,
}

impl ChunkSlot {
    /// The chunk has been generated and saved.
    pub fn is_present(&self) -> bool {
        self.offset >= 2 && self.sectors > 0
    }
}

/// The 1024 slots of a region file, indexed by `(x & 31) + (z & 31) * 32`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionHeader {
    pub slots: Vec<ChunkSlot>,
}

impl RegionHeader {
    pub fn empty() -> Self {
        Self { slots: vec![ChunkSlot::default(); 1024] }
    }

    /// Slot of the chunk at chunk coordinates `(cx, cz)` (any chunk of the region).
    pub fn slot(&self, cx: i32, cz: i32) -> ChunkSlot {
        self.slots[((cx & 31) + (cz & 31) * 32) as usize]
    }

    pub fn parse(bytes: &[u8]) -> Self {
        let mut slots = vec![ChunkSlot::default(); 1024];
        if bytes.len() < HEADER {
            // Being created: nothing usable yet.
            return Self { slots };
        }
        for (i, slot) in slots.iter_mut().enumerate() {
            let l = &bytes[i * 4..i * 4 + 4];
            let t = &bytes[4096 + i * 4..4096 + i * 4 + 4];
            *slot = ChunkSlot {
                offset: u32::from_be_bytes([0, l[0], l[1], l[2]]),
                sectors: l[3],
                timestamp: u32::from_be_bytes([t[0], t[1], t[2], t[3]]),
            };
        }
        Self { slots }
    }
}

/// Path of the region file holding chunk `(cx, cz)`.
pub fn region_file(region_dir: &Path, cx: i32, cz: i32) -> PathBuf {
    region_dir.join(format!("r.{}.{}.mca", cx >> 5, cz >> 5))
}

/// Read as much of `buf` as the file has (a short read is not an error).
fn read_up_to(f: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// The header of a region file, or `None` when the file does not exist
/// (no chunk of that region was ever saved).
pub fn read_header(path: &Path) -> Result<Option<RegionHeader>> {
    let mut f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut buf = vec![0u8; HEADER];
    let n = read_up_to(&mut f, &mut buf)?;
    Ok(Some(RegionHeader::parse(&buf[..n])))
}

/// Read and decode chunk `(cx, cz)` stored at `slot` of its region file.
///
/// Errors are [`Error::is_transient`] when the data looks like it is being
/// written: read the header again and retry.
pub fn read_chunk_nbt(region_dir: &Path, cx: i32, cz: i32, slot: ChunkSlot) -> Result<Compound> {
    if !slot.is_present() {
        return Err(Error::Torn("empty slot".into()));
    }
    let mut f = File::open(region_file(region_dir, cx, cz))?;
    f.seek(SeekFrom::Start(u64::from(slot.offset) * SECTOR))?;
    let mut head = [0u8; 5];
    if read_up_to(&mut f, &mut head)? < 5 {
        return Err(Error::Torn("chunk beyond the end of the file".into()));
    }
    let length = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
    let scheme = head[4];
    // The length counts the compression byte.
    if length == 0 || length + 4 > u64::from(slot.sectors) * SECTOR || length > MAX_CHUNK_BYTES {
        return Err(Error::Torn(format!("chunk length {length} does not fit its {} sectors", slot.sectors)));
    }
    let external = scheme & 0x80 != 0;
    let data = if external {
        drop(f);
        let path = region_dir.join(format!("c.{cx}.{cz}.mcc"));
        let f = match File::open(&path) {
            Ok(f) => f,
            // Being replaced by the game (written aside, then moved).
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(Error::Torn("external chunk file missing".into())),
            Err(e) => return Err(e.into()),
        };
        let mut data = Vec::new();
        f.take(MAX_EXTERNAL_BYTES).read_to_end(&mut data)?;
        data
    } else {
        let mut data = vec![0u8; (length - 1) as usize];
        if read_up_to(&mut f, &mut data)? < data.len() {
            return Err(Error::Torn("chunk cut short".into()));
        }
        data
    };
    let raw = decompress(scheme & 0x7F, data)?;
    let (_, root) = litestudio_nbt::from_bytes(&raw)?;
    Ok(root)
}

/// Uncompressed NBT bytes of a chunk stored with compression `scheme`.
fn decompress(scheme: u8, data: Vec<u8>) -> Result<Vec<u8>> {
    match scheme {
        // gzip and zlib: the NBT reader recognises and inflates them itself.
        1 | 2 => {
            if !matches!(data.as_slice(), [0x1F, 0x8B, ..] | [0x78, ..]) {
                return Err(Error::Torn("not compressed as announced".into()));
            }
            Ok(data)
        }
        3 => Ok(data),
        4 => lz4block::decode(&data),
        127 => Err(Error::Unsupported("chunk compressed by a mod (custom compression)".into())),
        other => Err(Error::Torn(format!("unknown compression {other}"))),
    }
}
