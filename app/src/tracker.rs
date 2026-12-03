//! Follows the projects in their worlds while the app runs, strictly
//! read-only like everything that touches a save:
//!
//! * every [`SCAN_EVERY`], the Litematica placements of every game folder are
//!   listed: a placed schematic stamped with a project id (or with the same
//!   blocks as a project) links that project to its world and position; any
//!   other one is offered as a new project;
//! * every [`READ_EVERY`], one linked project's area is brought up to date
//!   (only the chunks saved since are read again) and compared with the
//!   project. Only blocks of the build count: placing anything else changes
//!   nothing.
//!
//! The first reading after the app starts records what happened while it was
//! closed (a "catch-up" session: totals only).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui;
use glam::IVec3;
use litestudio_compare::{CompareOptions, Mirror, PropertyFilter, Rotation, Transform, compare};
use litestudio_schematic::{BlockBox, Litematic, Structure};
use litestudio_store::{Link, NewReading, SessionSource, Status};
use litestudio_world::litematica::{self, Placement};
use litestudio_world::{AreaReader, Dimension, World};

use crate::jobs::Job;
use crate::library::Library;
use crate::projects::Identity;

pub const SCAN_EVERY: Duration = Duration::from_secs(30);
pub const READ_EVERY: Duration = Duration::from_secs(30);
/// Margin read around a placement (it is exact).
const MARGIN: i32 = 4;

/// A schematic placed with Litematica that no project follows yet.
#[derive(Debug, Clone)]
pub struct Detected {
    /// Remembered when the user says no.
    pub key: String,
    pub placement: Placement,
    pub world: PathBuf,
    pub dimension: Dimension,
    pub identity: Identity,
}

struct Found {
    placement: Placement,
    world: PathBuf,
    dimension: Dimension,
    identity: Identity,
}

/// File → (modified, size, identity): placements are listed often, their
/// schematics only read again when they change.
type Identities = Arc<Mutex<HashMap<PathBuf, (SystemTime, u64, Identity)>>>;

/// What the tracker knows about one linked project.
#[derive(Default)]
struct Track {
    reader: Option<AreaReader>,
    target: Option<Arc<Structure>>,
    /// Base indices built at the last reading of this run.
    built: Option<Vec<u32>>,
    wrong: usize,
    last_read: Option<Instant>,
    error: Option<String>,
}

struct ReadOutcome {
    reader: AreaReader,
    target: Arc<Structure>,
    /// Stats and built indices, when the area changed (or on the first read).
    compared: Option<(litestudio_compare::CompareStats, Vec<u32>)>,
    play_ticks: Option<i64>,
    last_played: Option<i64>,
}

#[derive(Default)]
pub struct Tracker {
    scan: Option<Job<Vec<Found>>>,
    last_scan: Option<Instant>,
    identities: Identities,
    pub detected: Vec<Detected>,
    /// Keys already offered this run.
    offered: HashSet<String>,
    tracks: HashMap<String, Track>,
    reading: Option<(String, Job<ReadOutcome>)>,
    /// Projects to read as soon as possible ("Read now").
    urgent: Vec<String>,
}

/// Something worth a notification.
pub enum Event {
    Linked { project: String, world: String },
    Detected(String),
    Progress { project: String, placed: u64, removed: u64 },
    Finished(String),
}

fn same_place(a: &Link, b: &Link) -> bool {
    a.world_path == b.world_path
        && a.dimension == b.dimension
        && a.origin == b.origin
        && a.quarter_turns == b.quarter_turns
        && a.mirror == b.mirror
}

pub fn link_of(p: &Placement, world: &std::path::Path, dimension: Dimension) -> Link {
    Link {
        world_path: world.to_owned(),
        world_name: world.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        dimension: dimension.id().into(),
        origin: p.origin.to_array(),
        quarter_turns: p.quarter_turns(),
        mirror: p.mirror.clone(),
        source: "litematica".into(),
        linked_at: litestudio_store::now_ms(),
    }
}

/// The world area to read for `link`, and the capture → schematic transform.
fn area_of(link: &Link, bounds: BlockBox) -> (BlockBox, Transform) {
    let mirror = match link.mirror.as_str() {
        "FRONT_BACK" => Mirror::X,
        "LEFT_RIGHT" => Mirror::Z,
        _ => Mirror::None,
    };
    let t = Transform::new(Rotation::from_quarter_turns(link.quarter_turns), mirror, IVec3::from_array(link.origin));
    let world = t.apply_box(&bounds);
    let area = BlockBox::new(world.min - IVec3::splat(MARGIN), world.max + IVec3::splat(MARGIN));
    let inv = t.inverse();
    (area, Transform::new(inv.rotation, inv.mirror, inv.offset + inv.orient_pos(area.min)))
}

/// Blocks in `after` and not in `before`, and the other way (sorted lists).
fn counts(before: &[u32], after: &[u32]) -> (u64, u64) {
    let (mut placed, mut removed) = (0, 0);
    let (mut a, mut b) = (0, 0);
    while a < before.len() || b < after.len() {
        match (before.get(a), after.get(b)) {
            (Some(x), Some(y)) if x == y => {
                a += 1;
                b += 1;
            }
            (Some(x), Some(y)) if x < y => {
                removed += 1;
                a += 1;
            }
            (Some(_), None) => {
                removed += 1;
                a += 1;
            }
            _ => {
                placed += 1;
                b += 1;
            }
        }
    }
    (placed, removed)
}

fn scan(identities: &Identities) -> Vec<Found> {
    let mut out = Vec::new();
    for game in litestudio_world::game_dirs() {
        for p in litematica::find_placements(&game) {
            if !p.enabled {
                continue;
            }
            let Some((world, dimension)) = litematica::world_of(&p) else { continue };
            let Ok(meta) = std::fs::metadata(&p.schematic) else { continue };
            let (modified, len) = (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len());
            let cached = identities
                .lock()
                .ok()
                .and_then(|m| m.get(&p.schematic).filter(|c| c.0 == modified && c.1 == len).map(|c| c.2.clone()));
            let identity = match cached {
                Some(i) => i,
                None => match crate::projects::identify(&p.schematic) {
                    Ok((i, _)) => {
                        if let Ok(mut m) = identities.lock() {
                            m.insert(p.schematic.clone(), (modified, len, i.clone()));
                        }
                        i
                    }
                    Err(e) => {
                        log::info!("placement {}: {e}", p.name);
                        continue;
                    }
                },
            };
            out.push(Found { placement: p, world, dimension, identity });
        }
    }
    out
}

impl Tracker {
    /// Something is being read or listed (for the interface).
    pub fn reading(&self) -> Option<&str> {
        self.reading.as_ref().map(|(id, _)| id.as_str())
    }

    pub fn error(&self, project: &str) -> Option<&str> {
        self.tracks.get(project).and_then(|t| t.error.as_deref())
    }

    pub fn last_read(&self, project: &str) -> Option<Instant> {
        self.tracks.get(project).and_then(|t| t.last_read)
    }

    /// Read this project at the next tick.
    pub fn read_now(&mut self, project: &str) {
        if !self.urgent.iter().any(|p| p == project) {
            self.urgent.push(project.to_owned());
        }
    }

    /// Forget what was read for `project` (its link or target changed).
    pub fn reset(&mut self, project: &str) {
        self.tracks.remove(project);
    }

    pub fn take_detected(&mut self, key: &str) -> Option<Detected> {
        let i = self.detected.iter().position(|d| d.key == key)?;
        Some(self.detected.remove(i))
    }

    /// Advance: start or collect the background work. Cheap when idle.
    pub fn tick(&mut self, ctx: &egui::Context, lib: &mut Library) -> Vec<Event> {
        let mut events = Vec::new();
        if lib.store.is_none() || cfg!(test) {
            return events;
        }
        // Placements.
        if let Some(r) = self.scan.as_mut().and_then(Job::poll) {
            self.scan = None;
            if let Ok(found) = r {
                self.on_scan(found, lib, &mut events);
            }
        }
        if self.scan.is_none() && self.last_scan.is_none_or(|t| t.elapsed() >= SCAN_EVERY) {
            self.last_scan = Some(Instant::now());
            let ids = self.identities.clone();
            self.scan = Some(Job::spawn("Looking for placed schematics", ctx, move |_| Ok(scan(&ids))));
        }
        // Readings.
        if let Some((id, job)) = &mut self.reading
            && let Some(r) = job.poll()
        {
            let id = id.clone();
            self.reading = None;
            self.on_read(&id, r, lib, &mut events);
        }
        if self.reading.is_none() {
            self.start_next_read(ctx, lib);
        }
        ctx.request_repaint_after(Duration::from_secs(5));
        events
    }

    fn on_scan(&mut self, found: Vec<Found>, lib: &mut Library, events: &mut Vec<Event>) {
        let Some(store) = &lib.store else { return };
        let mut linked_now: HashSet<String> = HashSet::new();
        let mut changed = false;
        for f in found {
            let project = f
                .identity
                .project
                .as_ref()
                .and_then(|id| lib.projects.iter().find(|p| &p.id == id))
                .or_else(|| lib.projects.iter().find(|p| p.fingerprint == f.identity.fingerprint));
            match project {
                Some(p) => {
                    // One placement per project and scan (two copies placed: the first wins).
                    if !linked_now.insert(p.id.clone()) {
                        continue;
                    }
                    let link = link_of(&f.placement, &f.world, f.dimension);
                    let current = lib.links.iter().find(|(id, _)| id == &p.id).map(|(_, l)| l);
                    if current.is_some_and(|c| same_place(c, &link) || c.source == "manual") {
                        continue;
                    }
                    if let Err(e) = store.set_link(&p.id, Some(&link)) {
                        log::warn!("linking {}: {e}", p.name);
                        continue;
                    }
                    self.tracks.remove(&p.id);
                    self.read_now(&p.id);
                    changed = true;
                    events.push(Event::Linked { project: p.name.clone(), world: link.world_name });
                }
                None => {
                    let key =
                        format!("placement|{}|{}|{}", f.identity.fingerprint, f.world.display(), f.placement.origin);
                    if self.offered.contains(&key) || store.is_dismissed(&key).unwrap_or(true) {
                        continue;
                    }
                    self.offered.insert(key.clone());
                    events.push(Event::Detected(f.identity.name.clone()));
                    self.detected.push(Detected {
                        key,
                        placement: f.placement,
                        world: f.world,
                        dimension: f.dimension,
                        identity: f.identity,
                    });
                }
            }
        }
        if changed {
            lib.refresh();
        }
    }

    fn start_next_read(&mut self, ctx: &egui::Context, lib: &Library) {
        let Some(store) = &lib.store else { return };
        let followed = |id: &str| lib.projects.iter().find(|p| p.id == id).filter(|p| p.status != Status::Done);
        let due = |t: Option<&Track>| t.and_then(|t| t.last_read).is_none_or(|r| r.elapsed() >= READ_EVERY);
        let next = self.urgent.iter().find_map(|u| lib.links.iter().find(|(id, _)| id == u)).or_else(|| {
            lib.links
                .iter()
                .filter(|(id, _)| followed(id).is_some() && due(self.tracks.get(id)))
                .min_by_key(|(id, _)| self.tracks.get(id).and_then(|t| t.last_read))
        });
        let Some((id, link)) = next.cloned() else { return };
        self.urgent.retain(|u| u != &id);
        let track = self.tracks.entry(id.clone()).or_default();
        track.last_read = Some(Instant::now());
        let reader = track.reader.take();
        let target = track.target.clone();
        // Nothing known yet in this run: compare even if no chunk changed.
        let must_compare = track.built.is_none();
        let target_path = store.project_target(&id);
        let job = Job::spawn("Reading the world", ctx, move |job| {
            let target = match target {
                Some(t) => t,
                None => {
                    let lit = Litematic::read(&target_path).map_err(|e| format!("project file: {e}"))?;
                    Arc::new(Structure::from_litematic(&lit).map_err(|e| e.to_string())?)
                }
            };
            let world = World::open(&link.world_path).map_err(|e| format!("{}: {e}", link.world_name))?;
            let dim = Dimension::from_id(&link.dimension).unwrap_or_default();
            let dir =
                world.region_dir(dim).ok_or_else(|| format!("{}: no {} saved yet", link.world_name, dim.label()))?;
            let bounds = target.bounds().ok_or("the project is empty")?;
            let (area, expected) = area_of(&link, bounds);
            let mut reader = match reader {
                Some(r) if r.bounds == area => r,
                _ => AreaReader::new(&dir, area),
            };
            let report = reader.refresh(job.cancel_flag()).map_err(|e| e.to_string())?;
            let compared = (report.changed || must_compare).then(|| {
                let capture = reader.structure("world");
                let c =
                    compare(&target, &capture, &expected, &CompareOptions { ignore: PropertyFilter::IgnoreVolatile });
                (c.stats, c.built)
            });
            Ok(ReadOutcome {
                reader,
                target,
                compared,
                play_ticks: litestudio_world::play_ticks(&link.world_path),
                last_played: world.last_played,
            })
        });
        self.reading = Some((id, job));
    }

    fn on_read(&mut self, id: &str, r: Result<ReadOutcome, String>, lib: &mut Library, events: &mut Vec<Event>) {
        let track = self.tracks.entry(id.to_owned()).or_default();
        let o = match r {
            Ok(o) => o,
            Err(e) => {
                log::info!("tracking {id}: {e}");
                track.error = Some(e);
                return;
            }
        };
        track.error = None;
        track.reader = Some(o.reader);
        track.target = Some(o.target);
        let Some((stats, built)) = o.compared else { return };
        let Some(store) = &mut lib.store else { return };
        let Some(project) = lib.projects.iter().find(|p| p.id == id).cloned() else { return };
        let (built_n, remaining, wrong) = (stats.built as u64, stats.remaining as u64, stats.wrong as u64);
        let reading = |trigger: &str, placed: u64, removed: u64, source: SessionSource| NewReading {
            t: litestudio_store::now_ms(),
            trigger: trigger.into(),
            built: built_n,
            remaining,
            wrong,
            extra: stats.extra as u64,
            completion: f64::from(stats.completion) / 100.0,
            play_ticks: o.play_ticks,
            placed,
            removed,
            detail: serde_json::json!({ "outside_capture": stats.outside_capture }),
            source,
            played_until: o.last_played,
        };
        let record = match &track.built {
            // Within this run: exactly which blocks of the build changed.
            Some(prev) => {
                let (placed, removed) = counts(prev, &built);
                (placed + removed > 0 || stats.wrong != track.wrong)
                    .then(|| reading("live", placed, removed, SessionSource::Live))
            }
            // First reading of this run: against the last one recorded.
            None => match store.last_reading(id) {
                Ok(None) => Some(reading("initial", 0, 0, SessionSource::Live)),
                Ok(Some(last)) if last.built != built_n || last.wrong != wrong => Some(reading(
                    "catch_up",
                    built_n.saturating_sub(last.built),
                    last.built.saturating_sub(built_n),
                    SessionSource::CatchUp,
                )),
                _ => None,
            },
        };
        track.built = Some(built);
        track.wrong = stats.wrong;
        let Some(r) = record else { return };
        match store.record_reading(id, &r) {
            Ok(_) => {
                if r.placed + r.removed > 0 {
                    events.push(Event::Progress {
                        project: project.name.clone(),
                        placed: r.placed,
                        removed: r.removed,
                    });
                }
                lib.refresh();
                if project.status != Status::Done && lib.projects.iter().any(|p| p.id == id && p.status == Status::Done)
                {
                    events.push(Event::Finished(project.name));
                }
            }
            Err(e) => log::warn!("recording a reading: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_blocks_that_changed() {
        assert_eq!(counts(&[1, 2, 3], &[2, 3, 4, 5]), (2, 1));
        assert_eq!(counts(&[], &[1]), (1, 0));
        assert_eq!(counts(&[1], &[]), (0, 1));
        assert_eq!(counts(&[1, 2], &[1, 2]), (0, 0));
    }

    #[test]
    fn placement_area_maps_back_to_the_schematic() {
        let link = Link {
            world_path: "w".into(),
            world_name: "w".into(),
            dimension: "overworld".into(),
            origin: [100, 64, -20],
            quarter_turns: 1,
            mirror: "NONE".into(),
            source: "litematica".into(),
            linked_at: 0,
        };
        let bounds = BlockBox::new(IVec3::ZERO, IVec3::new(5, 3, 2));
        let (area, expected) = area_of(&link, bounds);
        assert_eq!(area.size(), IVec3::new(2 + 2 * MARGIN, 3 + 2 * MARGIN, 5 + 2 * MARGIN));
        // A schematic block placed in the world, seen in the capture (area
        // coordinates), comes back to where it was.
        let t = Transform::new(Rotation::from_quarter_turns(1), Mirror::None, IVec3::new(100, 64, -20));
        for p in [IVec3::ZERO, IVec3::new(4, 2, 1), IVec3::new(2, 1, 0)] {
            let in_capture = t.apply_pos(p) - area.min;
            assert_eq!(expected.apply_pos(in_capture), p);
        }
    }
}
