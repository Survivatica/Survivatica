//! A box of the world, read once then kept up to date: on each refresh only
//! the region headers are read, and only the chunks saved since are decoded
//! again.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use glam::IVec3;
use litestudio_schematic::{BlockBox, BlockState, Metadata, Structure};
use rayon::prelude::*;
use rustc_hash::FxHashMap;

use crate::chunk::parse_chunk;
use crate::region::{ChunkSlot, RegionHeader, read_chunk_nbt, read_header, region_file};
use crate::{Error, Result};

/// Attempts to read a chunk that does not check out (being saved).
const ATTEMPTS: u32 = 4;
const RETRY_DELAY: Duration = Duration::from_millis(50);

/// Blocks of one chunk inside the area, in area coordinates.
#[derive(Debug, Clone, Default)]
struct CachedChunk {
    /// Slot it was read from (`None`: not generated yet).
    slot: Option<ChunkSlot>,
    positions: Vec<IVec3>,
    /// Indices into [`AreaReader::palette`].
    states: Vec<u32>,
}

/// What a refresh did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadReport {
    /// Chunks covering the area.
    pub chunks: usize,
    /// Chunks decoded this time (saved since the previous read).
    pub reread: usize,
    /// Chunks never generated.
    pub missing: usize,
    /// Chunks that could not be read (kept as before, tried again next time).
    pub failed: usize,
    /// Most recent save time of the area's chunks (seconds since the epoch).
    pub newest_save: u32,
    /// Something changed since the previous read.
    pub changed: bool,
    pub duration: Duration,
}

/// Keeps the blocks of a box of the world (in **area coordinates**:
/// relative to `bounds.min`) in sync with the save.
pub struct AreaReader {
    region_dir: PathBuf,
    /// World coordinates, max exclusive.
    pub bounds: BlockBox,
    chunks: FxHashMap<(i32, i32), CachedChunk>,
    palette: Vec<BlockState>,
    index_of: FxHashMap<BlockState, u32>,
    /// Errors of chunks that failed last time, for the curious.
    pub last_error: Option<String>,
}

impl AreaReader {
    pub fn new(region_dir: &Path, bounds: BlockBox) -> Self {
        let air = BlockState::air();
        Self {
            region_dir: region_dir.to_owned(),
            bounds,
            chunks: FxHashMap::default(),
            palette: vec![air.clone()],
            index_of: FxHashMap::from_iter([(air, 0)]),
            last_error: None,
        }
    }

    pub fn origin(&self) -> IVec3 {
        self.bounds.min
    }

    fn chunk_range(&self) -> (IVec3, IVec3) {
        let min = self.bounds.min.div_euclid(IVec3::splat(16));
        let max = (self.bounds.max - IVec3::ONE).div_euclid(IVec3::splat(16));
        (min, max)
    }

    fn intern(&mut self, s: &BlockState) -> u32 {
        if let Some(&i) = self.index_of.get(s) {
            return i;
        }
        let i = self.palette.len() as u32;
        self.palette.push(s.clone());
        self.index_of.insert(s.clone(), i);
        i
    }

    /// Bring the area up to date with the save. The first call reads every
    /// chunk; later ones only those saved since.
    pub fn refresh(&mut self, cancel: &AtomicBool) -> Result<ReadReport> {
        let t = Instant::now();
        let (cmin, cmax) = self.chunk_range();
        let mut report = ReadReport::default();
        // Current slot of every chunk of the area, region by region.
        let mut headers: FxHashMap<(i32, i32), Option<RegionHeader>> = FxHashMap::default();
        let mut todo: Vec<((i32, i32), ChunkSlot)> = Vec::new();
        for cz in cmin.z..=cmax.z {
            for cx in cmin.x..=cmax.x {
                report.chunks += 1;
                let region = (cx >> 5, cz >> 5);
                let header = match headers.entry(region) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        e.insert(read_header(&region_file(&self.region_dir, cx, cz))?)
                    }
                };
                let slot = header.as_ref().map(|h| h.slot(cx, cz)).filter(ChunkSlot::is_present);
                match slot {
                    None => {
                        report.missing += 1;
                        let had = self.chunks.insert((cx, cz), CachedChunk::default());
                        report.changed |= had.is_some_and(|c| c.slot.is_some());
                    }
                    Some(s) => {
                        report.newest_save = report.newest_save.max(s.timestamp);
                        if self.chunks.get(&(cx, cz)).and_then(|c| c.slot) != Some(s) {
                            todo.push(((cx, cz), s));
                        }
                    }
                }
            }
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Format("cancelled".into()));
        }

        let dir = self.region_dir.clone();
        let bounds = self.bounds;
        let read: Vec<((i32, i32), Result<Decoded>)> = todo
            .par_iter()
            .map(|&((cx, cz), slot)| {
                if cancel.load(Ordering::Relaxed) {
                    return ((cx, cz), Err(Error::Format("cancelled".into())));
                }
                ((cx, cz), read_with_retry(&dir, cx, cz, slot, bounds))
            })
            .collect();
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Format("cancelled".into()));
        }
        self.last_error = None;
        for (key, r) in read {
            match r {
                Ok(d) => {
                    let states = d.states.iter().map(|&local| self.intern(&d.palette[local as usize])).collect();
                    self.chunks.insert(key, CachedChunk { slot: Some(d.slot), positions: d.positions, states });
                    report.reread += 1;
                    report.changed = true;
                }
                Err(e) => {
                    report.failed += 1;
                    self.last_error = Some(format!("chunk {} {}: {e}", key.0, key.1));
                }
            }
        }
        report.duration = t.elapsed();
        Ok(report)
    }

    /// Blocks of the area as a structure in area coordinates (its source box
    /// is the whole area).
    pub fn structure(&self, name: &str) -> Structure {
        let mut keys: Vec<&(i32, i32)> = self.chunks.keys().collect();
        keys.sort_unstable();
        let total = self.chunks.values().map(|c| c.positions.len()).sum();
        let (mut positions, mut states) = (Vec::with_capacity(total), Vec::with_capacity(total));
        for k in keys {
            let c = &self.chunks[k];
            positions.extend_from_slice(&c.positions);
            states.extend_from_slice(&c.states);
        }
        Structure {
            palette: self.palette.clone(),
            positions,
            states,
            source_boxes: vec![BlockBox::new(IVec3::ZERO, self.bounds.size())],
            tile_entities: Vec::new(),
            entities: Vec::new(),
            block_ticks: Vec::new(),
            fluid_ticks: Vec::new(),
            version: litestudio_schematic::DEFAULT_VERSION,
            sub_version: Some(litestudio_schematic::DEFAULT_SUB_VERSION),
            data_version: 0,
            metadata: Metadata { name: name.to_owned(), ..Metadata::default() },
        }
    }
}

/// A chunk's blocks inside the area, with a palette of its own.
struct Decoded {
    slot: ChunkSlot,
    palette: Vec<BlockState>,
    positions: Vec<IVec3>,
    states: Vec<u32>,
}

/// Read a chunk; when it does not check out, read the header again (the
/// chunk may have moved) and retry a little later.
fn read_with_retry(dir: &Path, cx: i32, cz: i32, mut slot: ChunkSlot, bounds: BlockBox) -> Result<Decoded> {
    let mut attempt = 0;
    loop {
        let r = read_chunk_nbt(dir, cx, cz, slot).and_then(|root| {
            let chunk = parse_chunk(&root)?;
            if (chunk.x, chunk.z) != (cx, cz) {
                return Err(Error::Torn(format!("found chunk {} {} instead", chunk.x, chunk.z)));
            }
            Ok(decode(&chunk, slot, bounds))
        });
        attempt += 1;
        match r {
            Err(e) if e.is_transient() && attempt < ATTEMPTS => {
                std::thread::sleep(RETRY_DELAY);
                if let Some(h) = read_header(&region_file(dir, cx, cz))? {
                    slot = h.slot(cx, cz);
                }
            }
            r => return r,
        }
    }
}

fn decode(chunk: &crate::ChunkData, slot: ChunkSlot, bounds: BlockBox) -> Decoded {
    let mut palette: Vec<BlockState> = Vec::new();
    let mut local: FxHashMap<BlockState, u32> = FxHashMap::default();
    let (mut positions, mut states) = (Vec::new(), Vec::new());
    let base = IVec3::new(chunk.x * 16, 0, chunk.z * 16);
    for s in &chunk.sections {
        let y0 = s.y * 16;
        if y0 + 16 <= bounds.min.y || y0 >= bounds.max.y {
            continue;
        }
        // Palette entries of this section → chunk palette (air → None).
        let map: Vec<Option<u32>> = s
            .palette
            .iter()
            .map(|st| {
                (!st.is_air()).then(|| {
                    *local.entry(st.clone()).or_insert_with(|| {
                        palette.push(st.clone());
                        palette.len() as u32 - 1
                    })
                })
            })
            .collect();
        if map.iter().all(Option::is_none) {
            continue;
        }
        for i in 0..4096usize {
            let entry = match &s.indices {
                Some(ix) => ix[i] as usize,
                None => 0,
            };
            let Some(state) = map[entry] else { continue };
            let p = base + IVec3::new((i & 15) as i32, y0 + (i >> 8) as i32, ((i >> 4) & 15) as i32);
            if bounds.contains(p) {
                positions.push(p - bounds.min);
                states.push(state);
            }
        }
    }
    Decoded { slot, palette, positions, states }
}
