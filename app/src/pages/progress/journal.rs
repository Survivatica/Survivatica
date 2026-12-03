//! Local statistics about build progress read from a world save.
//!
//! Every reading that changes something is appended as one JSON line to
//! `<app data>/stats/progress.jsonl`. Nothing leaves the computer; the file
//! is meant to feed future statistics pages.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use litestudio_compare::{CompareStats, Comparison};
use litestudio_schematic::Structure;
use serde_json::json;

/// Why the world was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// First reading of an area.
    Initial,
    /// "Refresh" button.
    Manual,
    /// Automatic refresh.
    Live,
}

impl Trigger {
    fn as_str(self) -> &'static str {
        match self {
            Trigger::Initial => "initial",
            Trigger::Manual => "manual",
            Trigger::Live => "live",
        }
    }
}

/// Where and what was read, for the record.
#[derive(Debug, Clone)]
pub struct ReadInfo {
    pub world: PathBuf,
    pub world_name: String,
    pub dimension: &'static str,
    pub area_min: [i32; 3],
    pub area_size: [i32; 3],
    pub chunks_reread: usize,
    pub read_time: Duration,
    pub trigger: Trigger,
}

/// Blocks that became built (or stopped being built) between two readings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Delta {
    /// Block id → count.
    pub placed: BTreeMap<String, u32>,
    pub removed: BTreeMap<String, u32>,
}

impl Delta {
    pub fn placed_total(&self) -> u32 {
        self.placed.values().sum()
    }

    pub fn removed_total(&self) -> u32 {
        self.removed.values().sum()
    }
}

/// Difference of two sorted lists of base indices, by block id.
pub fn delta(base: &Structure, before: &[u32], after: &[u32]) -> Delta {
    let mut d = Delta::default();
    let id = |i: u32| base.palette[base.states[i as usize] as usize].id().to_owned();
    let (mut a, mut b) = (0, 0);
    while a < before.len() || b < after.len() {
        match (before.get(a), after.get(b)) {
            (Some(&x), Some(&y)) if x == y => {
                a += 1;
                b += 1;
            }
            (Some(&x), Some(&y)) if x < y => {
                *d.removed.entry(id(x)).or_default() += 1;
                a += 1;
            }
            (Some(&x), None) => {
                *d.removed.entry(id(x)).or_default() += 1;
                a += 1;
            }
            (_, Some(&y)) => {
                *d.placed.entry(id(y)).or_default() += 1;
                b += 1;
            }
            (None, None) => break,
        }
    }
    d
}

/// Progress during this session of the page (since the first reading).
#[derive(Debug, Clone)]
pub struct Session {
    pub started: Instant,
    pub start_built: usize,
    pub placed: u64,
    pub removed: u64,
    pub readings: u32,
    /// Last time something was placed or removed.
    pub last_change: Option<Instant>,
}

impl Session {
    pub fn new(stats: &CompareStats) -> Self {
        Self {
            started: Instant::now(),
            start_built: stats.built,
            placed: 0,
            removed: 0,
            readings: 1,
            last_change: None,
        }
    }

    /// Net blocks built per hour since the start, once there is something to measure.
    pub fn rate_per_hour(&self, built_now: usize) -> Option<f64> {
        let hours = self.started.elapsed().as_secs_f64() / 3600.0;
        let net = built_now as f64 - self.start_built as f64;
        (hours > 60.0 / 3600.0 && net > 0.0).then(|| net / hours)
    }
}

fn journal_path() -> Option<PathBuf> {
    // Tests never write to the user's statistics.
    if cfg!(test) {
        return None;
    }
    Some(eframe::storage_dir(crate::branding::APP_ID)?.join("stats").join("progress.jsonl"))
}

fn unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// One line of the journal.
pub fn entry(schematic: &Path, info: &ReadInfo, cmp: &Comparison, delta: Option<&Delta>) -> serde_json::Value {
    let s = &cmp.stats;
    let t = &cmp.transform;
    json!({
        "t": unix_ms(),
        "event": "world_progress",
        "trigger": info.trigger.as_str(),
        "schematic": schematic.display().to_string(),
        "world": info.world.display().to_string(),
        "world_name": info.world_name,
        "dimension": info.dimension,
        "area_min": info.area_min,
        "area_size": info.area_size,
        "transform": {
            "rotation": t.rotation.degrees(),
            "mirror": format!("{:?}", t.mirror),
            "offset": [t.offset.x, t.offset.y, t.offset.z],
        },
        "base_blocks": s.base_blocks,
        "built": s.built,
        "remaining": s.remaining,
        "wrong": s.wrong,
        "extra": s.extra,
        "completion": s.completion,
        "chunks_reread": info.chunks_reread,
        "read_ms": info.read_time.as_millis() as u64,
        "placed": delta.map(|d| &d.placed),
        "removed": delta.map(|d| &d.removed),
    })
}

/// Append `line` to the journal (in the background: it touches the disk).
pub fn append(line: serde_json::Value) {
    let Some(path) = journal_path() else { return };
    std::thread::spawn(move || {
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
            writeln!(f, "{line}")
        };
        if let Err(e) = write() {
            log::warn!("progress journal: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::IVec3;
    use litestudio_schematic::{BlockBox, BlockState, Metadata};

    #[test]
    fn delta_by_block() {
        let base = Structure {
            palette: vec![BlockState::air(), BlockState::simple("stone"), BlockState::simple("dirt")],
            positions: (0..4).map(|x| IVec3::new(x, 0, 0)).collect(),
            states: vec![1, 1, 2, 2],
            source_boxes: vec![BlockBox::new(IVec3::ZERO, IVec3::new(4, 1, 1))],
            tile_entities: Vec::new(),
            entities: Vec::new(),
            block_ticks: Vec::new(),
            fluid_ticks: Vec::new(),
            version: 7,
            sub_version: None,
            data_version: 0,
            metadata: Metadata::default(),
        };
        let d = delta(&base, &[0, 2], &[1, 2, 3]);
        assert_eq!(d.placed, BTreeMap::from([("minecraft:stone".into(), 1), ("minecraft:dirt".into(), 1)]));
        assert_eq!(d.removed, BTreeMap::from([("minecraft:stone".into(), 1)]));
        assert_eq!((d.placed_total(), d.removed_total()), (2, 1));
    }
}
