//! "World save" source of the Progress page: pick a world, say roughly where
//! the build is (or take Litematica's placement), read that area — strictly
//! read-only — and keep it up to date.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use glam::IVec3;
use litestudio_compare::{Mirror, Rotation, Transform};
use litestudio_schematic::{BlockBox, Structure};
use litestudio_world::litematica::{self, Placement};
use litestudio_world::{AreaReader, Dimension, ReadReport, SaveEntry, World, find_saves};

use super::journal::Trigger;
use crate::jobs::Job;
use crate::theme::{self, color, format_count};
use crate::{dialogs, icons};

/// Seconds between two automatic checks of the save.
pub const LIVE_INTERVALS: [u64; 4] = [2, 5, 15, 60];
/// Refuse areas larger than this many blocks (memory).
const MAX_AREA: u64 = 200_000_000;
/// Margin around a Litematica placement (it is exact).
const PLACEMENT_MARGIN: i32 = 4;

/// A reading of the area, handed to the page.
pub struct Reading {
    pub structure: Arc<Structure>,
    pub report: ReadReport,
    pub trigger: Trigger,
    /// Capture → base transform known in advance (Litematica placement).
    pub expected: Option<Transform>,
    /// The area itself changed: align again.
    pub new_area: bool,
}

/// A read in progress: why, whether the area is new, and the job (which
/// gives the reader back).
type ReadJob = (Trigger, bool, Job<(AreaReader, Result<ReadReport, String>)>);

/// Where to read.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Locate {
    /// Approximate centre (X, Z) and ground level (Y) of the build.
    Around { center: IVec3, margin: i32 },
    /// A Litematica placement (index into `placements`).
    Placement(usize),
}

pub struct WorldSource {
    saves_job: Option<Job<Vec<SaveEntry>>>,
    saves: Vec<SaveEntry>,
    folder_dialog: Option<Job<Option<PathBuf>>>,
    open_job: Option<Job<World>>,
    pub world: Option<World>,
    pub dimension: Dimension,
    center: IVec3,
    margin: i32,
    locate: Locate,
    placements: Vec<Placement>,
    placements_job: Option<Job<Vec<Placement>>>,
    /// The reader, absent while a read runs (the job owns it).
    area: Option<AreaReader>,
    read_job: Option<ReadJob>,
    pub live: bool,
    pub live_interval: u64,
    last_check: Option<Instant>,
    pub last_report: Option<(Instant, ReadReport)>,
    expected: Option<Transform>,
    /// Schematic the placements were looked up for.
    placements_for: Option<PathBuf>,
    /// Where the build stands, to use once the world being opened is ready
    /// (a project's placement).
    pending: Option<(Dimension, Placement)>,
    /// Read the area as soon as the page can (it needs the schematic).
    want_read: bool,
}

impl Default for WorldSource {
    fn default() -> Self {
        Self {
            saves_job: None,
            saves: Vec::new(),
            folder_dialog: None,
            open_job: None,
            world: None,
            dimension: Dimension::Overworld,
            center: IVec3::new(0, 64, 0),
            margin: 16,
            locate: Locate::Around { center: IVec3::new(0, 64, 0), margin: 16 },
            placements: Vec::new(),
            placements_job: None,
            area: None,
            read_job: None,
            live: false,
            live_interval: 5,
            last_check: None,
            last_report: None,
            expected: None,
            placements_for: None,
            pending: None,
            want_read: false,
        }
    }
}

fn rotation_of(p: &Placement) -> Rotation {
    Rotation::from_quarter_turns(p.quarter_turns())
}

fn mirror_of(p: &Placement) -> Mirror {
    match p.mirror.as_str() {
        "FRONT_BACK" => Mirror::X,
        "LEFT_RIGHT" => Mirror::Z,
        _ => Mirror::None,
    }
}

/// Schematic → world mapping of a Litematica placement.
fn placement_transform(p: &Placement) -> Transform {
    Transform::new(rotation_of(p), mirror_of(p), p.origin)
}

impl WorldSource {
    #[cfg(test)]
    pub fn is_busy(&self) -> bool {
        self.saves_job.is_some() || self.open_job.is_some() || self.read_job.is_some() || self.placements_job.is_some()
    }

    pub fn has_area(&self) -> bool {
        self.area.is_some() || self.read_job.is_some()
    }

    /// World area read, in world coordinates.
    pub fn area_bounds(&self) -> Option<BlockBox> {
        self.area.as_ref().map(|a| a.bounds)
    }

    pub fn last_error(&self) -> Option<&str> {
        self.area.as_ref().and_then(|a| a.last_error.as_deref())
    }

    /// Look for worlds once, when the source is first shown.
    fn ensure_saves(&mut self, ctx: &egui::Context) {
        if self.saves_job.is_none() && self.saves.is_empty() && self.world.is_none() && self.open_job.is_none() {
            self.saves_job = Some(Job::spawn("Looking for worlds", ctx, |_| Ok(find_saves())));
        }
    }

    fn open_world(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.open_job =
            Some(Job::spawn("Opening the world", ctx, move |_| World::open(&path).map_err(|e| e.to_string())));
    }

    fn lookup_placements(&mut self, ctx: &egui::Context, schematic: &Path) {
        let Some(game_dir) = self.world.as_ref().and_then(World::game_dir) else {
            self.placements.clear();
            return;
        };
        let schematic = schematic.to_owned();
        self.placements_for = Some(schematic.clone());
        self.placements_job = Some(Job::spawn("Looking for Litematica placements", ctx, move |_| {
            Ok(litematica::placements_of(&game_dir, &schematic))
        }));
    }

    /// Open `world` and read the build where `placement` puts it (from a
    /// project: its world and position are known).
    pub fn follow(&mut self, ctx: &egui::Context, world: PathBuf, dimension: Dimension, placement: Placement) {
        self.pending = Some((dimension, placement));
        self.open_world(ctx, world);
    }

    /// A read was asked for and the page should start it now.
    pub fn take_want_read(&mut self) -> bool {
        std::mem::take(&mut self.want_read)
    }

    /// The area to read for the current choice, and the transform it implies.
    fn target(&self, base: &Structure) -> Option<(BlockBox, Option<Transform>)> {
        let bounds = base.bounds()?;
        match self.locate {
            Locate::Placement(i) => {
                let p = self.placements.get(i)?;
                let t = placement_transform(p);
                let world = t.apply_box(&bounds);
                let area = BlockBox::new(
                    world.min - IVec3::splat(PLACEMENT_MARGIN),
                    world.max + IVec3::splat(PLACEMENT_MARGIN),
                );
                // Capture (area coordinates) → base: world → schematic, shifted by the area corner.
                let inv = t.inverse();
                let expected = Transform::new(inv.rotation, inv.mirror, inv.offset + inv.orient_pos(area.min));
                Some((area, Some(expected)))
            }
            Locate::Around { center, margin } => {
                let size = bounds.size();
                // The rotation is unknown: the widest side in both directions.
                let half = (size.x.max(size.z) + 1) / 2 + margin;
                let min = IVec3::new(center.x - half, center.y - margin, center.z - half);
                let max = IVec3::new(center.x + half, center.y + size.y + margin, center.z + half);
                Some((BlockBox::new(min, max), None))
            }
        }
    }

    /// Start reading the chosen area from scratch.
    pub fn start_read(&mut self, ctx: &egui::Context, base: &Structure) -> Result<(), String> {
        let world = self.world.as_ref().ok_or("choose a world first")?;
        let dir =
            world.region_dir(self.dimension).ok_or_else(|| format!("no {} in this world", self.dimension.label()))?;
        let (area, expected) = self.target(base).ok_or("the schematic is empty")?;
        if area.volume() > MAX_AREA {
            return Err(format!("area too large ({} blocks): reduce the margin", format_count(area.volume())));
        }
        self.expected = expected;
        self.area = None;
        self.last_report = None;
        self.spawn_read(ctx, AreaReader::new(&dir, area), Trigger::Initial, true);
        Ok(())
    }

    fn spawn_read(&mut self, ctx: &egui::Context, mut reader: AreaReader, trigger: Trigger, new_area: bool) {
        let label = if new_area { "Reading the world" } else { "Refreshing from the world" };
        let job = Job::spawn(label, ctx, move |job| {
            let r = reader.refresh(job.cancel_flag()).map_err(|e| e.to_string());
            Ok((reader, r))
        });
        self.read_job = Some((trigger, new_area, job));
        self.last_check = Some(Instant::now());
    }

    /// Read again what was saved since (manual refresh or live).
    pub fn refresh(&mut self, ctx: &egui::Context, trigger: Trigger) {
        if self.read_job.is_some() {
            return;
        }
        if let Some(reader) = self.area.take() {
            self.spawn_read(ctx, reader, trigger, false);
        }
    }

    /// Advance background work; returns a reading when one completes.
    pub fn poll(&mut self, ctx: &egui::Context, errors: &mut Vec<String>) -> Option<Reading> {
        if let Some(r) = self.saves_job.as_mut().and_then(Job::poll) {
            self.saves_job = None;
            self.saves = r.unwrap_or_default();
            // The world played last is the likely one.
            if self.world.is_none()
                && self.open_job.is_none()
                && let Some(first) = self.saves.first()
            {
                let path = first.path.clone();
                self.open_world(ctx, path);
            }
        }
        if let Some(r) = self.folder_dialog.as_mut().and_then(Job::poll) {
            self.folder_dialog = None;
            if let Ok(Some(path)) = r {
                self.open_world(ctx, path);
            }
        }
        if let Some(r) = self.open_job.as_mut().and_then(Job::poll) {
            self.open_job = None;
            match r {
                Ok(w) => {
                    if let Some(p) = w.player {
                        self.dimension = p.dimension;
                        self.center = p.pos.floor().as_ivec3();
                    }
                    if w.region_dir(self.dimension).is_none() {
                        self.dimension = w.dimensions().first().copied().unwrap_or_default();
                    }
                    self.world = Some(w);
                    self.area = None;
                    self.last_report = None;
                    self.placements.clear();
                    self.placements_for = None;
                    self.locate = Locate::Around { center: self.center, margin: self.margin };
                    if let Some((dim, placement)) = self.pending.take() {
                        self.dimension = dim;
                        self.placements_for = Some(placement.schematic.clone());
                        self.placements = vec![placement];
                        self.locate = Locate::Placement(0);
                        self.want_read = true;
                    }
                }
                Err(e) => errors.push(format!("Cannot open this world: {e}")),
            }
        }
        if let Some(r) = self.placements_job.as_mut().and_then(Job::poll) {
            self.placements_job = None;
            self.placements = r.unwrap_or_default();
            if !self.placements.is_empty() && self.area.is_none() && self.read_job.is_none() {
                self.locate = Locate::Placement(0);
            }
        }
        if let Some(r) = self.read_job.as_mut().and_then(|(_, _, j)| j.poll()) {
            let (trigger, new_area, _) = self.read_job.take().expect("polled above");
            match r {
                Ok((reader, Ok(report))) => {
                    self.last_report = Some((Instant::now(), report));
                    let reading = (new_area || report.changed).then(|| Reading {
                        structure: Arc::new(reader.structure("World area")),
                        report,
                        trigger,
                        expected: self.expected,
                        new_area,
                    });
                    self.area = Some(reader);
                    if trigger != Trigger::Live && report.failed > 0 {
                        errors.push(format!(
                            "{} chunks could not be read (being saved?): they will be read again on the next refresh",
                            report.failed
                        ));
                    }
                    return reading;
                }
                Ok((reader, Err(e))) => {
                    // Keep what was read before: the next refresh tries again.
                    if !new_area {
                        self.area = Some(reader);
                    }
                    if trigger != Trigger::Live {
                        errors.push(format!("Cannot read the world: {e}"));
                    }
                }
                Err(e) => errors.push(format!("Cannot read the world: {e}")),
            }
        }
        // Live: check the save regularly (only the region headers are read
        // when nothing changed).
        if self.live && self.area.is_some() && self.read_job.is_none() {
            let every = Duration::from_secs(self.live_interval);
            match self.last_check {
                Some(t) if t.elapsed() < every => ctx.request_repaint_after(every - t.elapsed()),
                _ => self.refresh(ctx, Trigger::Live),
            }
        }
        None
    }

    /// The source card. `base`/`schematic`: the document.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        base: &Structure,
        schematic: &Path,
        errors: &mut Vec<String>,
    ) {
        self.ensure_saves(ctx);
        if self.world.is_some() && self.placements_job.is_none() && self.placements_for.as_deref() != Some(schematic) {
            self.lookup_placements(ctx, schematic);
        }
        ui.label(
            RichText::new(
                "Reads the build straight from a world save. Read-only: Survivatica never writes to the world \
                 and can read it while you play.",
            )
            .color(color::TEXT_DIM)
            .size(12.5),
        );
        ui.add_space(4.0);

        // World
        ui.horizontal(|ui| {
            ui.label("World");
            let current = self.world.as_ref().map(|w| w.name.clone());
            let selected = match (&current, &self.open_job) {
                (_, Some(_)) => "Opening…".to_owned(),
                (Some(n), _) => n.clone(),
                (None, _) if self.saves_job.is_some() => "Looking for worlds…".to_owned(),
                (None, _) => "Choose a world".to_owned(),
            };
            let mut chosen = None;
            egui::ComboBox::from_id_salt("progress-world").width(220.0).selected_text(selected).show_ui(ui, |ui| {
                if self.saves.is_empty() {
                    ui.label(RichText::new("No world found: use Browse…").color(color::TEXT_DIM));
                }
                for s in &self.saves {
                    let is_current = self.world.as_ref().is_some_and(|w| w.root == s.path);
                    let text = format!("{}  ·  {}", s.folder, s.source);
                    if ui.selectable_label(is_current, text).on_hover_text(s.path.display().to_string()).clicked() {
                        chosen = Some(s.path.clone());
                    }
                }
            });
            if let Some(p) = chosen {
                self.open_world(ctx, p);
            }
            if ui
                .add_enabled(
                    self.folder_dialog.is_none(),
                    egui::Button::new(format!("{}  Browse…", icons::FOLDER_OPEN)),
                )
                .clicked()
            {
                self.folder_dialog = Some(dialogs::pick_folder(ctx));
            }
        });
        let Some(world) = self.world.clone() else { return };
        ui.label(
            RichText::new(format!(
                "{}{}",
                world.root.display(),
                world.version_name.as_ref().map(|v| format!("  ·  Minecraft {v}")).unwrap_or_default()
            ))
            .color(color::TEXT_FAINT)
            .size(11.5),
        );

        // Dimension
        let dims = world.dimensions();
        if dims.is_empty() {
            ui.label(RichText::new("This world has no saved chunks yet.").color(color::WARNING));
            return;
        }
        if dims.len() > 1 {
            ui.horizontal(|ui| {
                ui.label("Dimension");
                let options: Vec<(Dimension, &str)> = dims.iter().map(|&d| (d, d.label())).collect();
                if theme::segmented(ui, &mut self.dimension, &options) {
                    self.area = None;
                }
            });
        }
        ui.add_space(6.0);

        // Position
        ui.label(RichText::new("Where is the build?").strong());
        if !self.placements.is_empty() {
            for (i, p) in self.placements.iter().enumerate() {
                let text = format!(
                    "Litematica placement “{}” at {} {} {}{}",
                    if p.name.is_empty() { "?" } else { &p.name },
                    p.origin.x,
                    p.origin.y,
                    p.origin.z,
                    if p.quarter_turns() != 0 {
                        format!(", rotated {}°", u32::from(p.quarter_turns()) * 90)
                    } else {
                        String::new()
                    }
                );
                if ui
                    .radio(self.locate == Locate::Placement(i), text)
                    .on_hover_text(p.source.display().to_string())
                    .clicked()
                {
                    self.locate = Locate::Placement(i);
                }
            }
            let around = Locate::Around { center: self.center, margin: self.margin };
            if ui.radio(matches!(self.locate, Locate::Around { .. }), "Approximate position").clicked() {
                self.locate = around;
            }
        }
        if matches!(self.locate, Locate::Around { .. }) {
            egui::Grid::new("world-pos").num_columns(2).spacing(egui::vec2(10.0, 4.0)).show(ui, |ui| {
                ui.label("Centre X / Z");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut self.center.x).speed(1.0));
                    ui.add(egui::DragValue::new(&mut self.center.z).speed(1.0));
                });
                ui.end_row();
                ui.label("Ground level Y");
                ui.add(egui::DragValue::new(&mut self.center.y).speed(0.5).range(-64..=320));
                ui.end_row();
                ui.label("Margin");
                ui.add(egui::DragValue::new(&mut self.margin).speed(0.5).range(0..=256).suffix(" blocks"))
                    .on_hover_text("How far the build may be from this position.");
                ui.end_row();
            });
            if let Some(p) = world.player
                && ui
                    .small_button(format!(
                        "{}  Use my position ({:.0} {:.0} {:.0})",
                        icons::CROSSHAIR,
                        p.pos.x,
                        p.pos.y,
                        p.pos.z
                    ))
                    .on_hover_text(
                        "Where you were at the last save. Stand in the middle of the build, then pause the game.",
                    )
                    .clicked()
            {
                self.center = p.pos.floor().as_ivec3();
                if world.region_dir(p.dimension).is_some() {
                    self.dimension = p.dimension;
                }
            }
            self.locate = Locate::Around { center: self.center, margin: self.margin };
        }
        if let Some((area, _)) = self.target(base) {
            let s = area.size();
            ui.label(
                RichText::new(format!(
                    "Area read: {} × {} × {} blocks from {} {} {}",
                    s.x, s.y, s.z, area.min.x, area.min.y, area.min.z
                ))
                .color(color::TEXT_FAINT)
                .size(11.5),
            );
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let label = if self.area.is_some() { "Read this area again" } else { "Read the world" };
            let clicked = if self.area.is_some() {
                ui.add_enabled(
                    self.read_job.is_none(),
                    egui::Button::new(format!("{}  {label}", icons::GLOBE_HEMISPHERE_WEST)),
                )
                .clicked()
            } else {
                ui.add_enabled_ui(self.read_job.is_none(), |ui| {
                    theme::primary_button(ui, format!("{}  {label}", icons::GLOBE_HEMISPHERE_WEST))
                })
                .inner
                .clicked()
            };
            if clicked && let Err(e) = self.start_read(ctx, base) {
                errors.push(e);
            }
            if self.read_job.is_some() {
                ui.spinner();
            }
        });
    }

    /// Refresh controls, once an area has been read.
    pub fn refresh_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.has_area() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.read_job.is_none(),
                    egui::Button::new(format!("{}  Refresh", icons::ARROWS_CLOCKWISE)),
                )
                .on_hover_text("Read what the game saved since")
                .clicked()
            {
                self.refresh(ctx, Trigger::Manual);
            }
            ui.toggle_value(&mut self.live, format!("{}  Live", icons::LIGHTNING))
                .on_hover_text("Check the save regularly and update by itself");
            if self.live {
                egui::ComboBox::from_id_salt("live-interval")
                    .width(90.0)
                    .selected_text(format!("every {} s", self.live_interval))
                    .show_ui(ui, |ui| {
                        for s in LIVE_INTERVALS {
                            ui.selectable_value(&mut self.live_interval, s, format!("every {s} s"));
                        }
                    });
            }
            if self.read_job.is_some() {
                ui.spinner();
            }
        });
        if let Some((at, r)) = &self.last_report {
            let ago = at.elapsed().as_secs();
            let saved = r.newest_save;
            let age = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs())
                .saturating_sub(u64::from(saved));
            let mut text = format!(
                "Checked {} ago · {} chunks ({} read, {:.0} ms)",
                short_duration(ago),
                r.chunks,
                r.reread,
                r.duration.as_secs_f64() * 1000.0
            );
            if saved > 0 {
                text.push_str(&format!(" · last saved by the game {} ago", short_duration(age)));
            }
            ui.label(RichText::new(text).color(color::TEXT_FAINT).size(11.5));
            if r.failed > 0 {
                let mut msg = format!("{} chunks could not be read: they will be read again.", r.failed);
                if let Some(e) = self.last_error() {
                    msg.push_str(&format!(" ({e})"));
                }
                ui.label(RichText::new(msg).color(color::WARNING).size(11.5));
            }
            if self.live {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
        ui.label(
            RichText::new(
                "The game saves a changed chunk within about 10 seconds. Open the pause menu (singleplayer) to save \
                 everything at once.",
            )
            .color(color::TEXT_FAINT)
            .size(11.5),
        );
    }

    #[cfg(test)]
    pub fn use_world_for_test(&mut self, path: &Path, center: IVec3, margin: i32) {
        self.world = Some(World::open(path).unwrap());
        self.center = center;
        self.margin = margin;
        self.locate = Locate::Around { center, margin };
        self.placements_for = Some(PathBuf::new());
    }

    #[cfg(test)]
    pub fn start_read_for_test(&mut self, ctx: &egui::Context, base: &Structure) {
        self.start_read(ctx, base).unwrap();
    }

    /// Open a world given by path (dropped folder).
    pub fn open_path(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.open_world(ctx, path);
    }
}

fn short_duration(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs} s"),
        60..3600 => format!("{} min", secs / 60),
        3600..86_400 => format!("{} h {:02} min", secs / 3600, secs % 3600 / 60),
        _ => format!("{} days", secs / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_gives_the_capture_transform() {
        // Schematic block (2, 0, 1) placed at origin (100, 64, -20), rotated 90°.
        let p = Placement {
            name: "x".into(),
            schematic: PathBuf::new(),
            origin: IVec3::new(100, 64, -20),
            rotation: "CLOCKWISE_90".into(),
            mirror: "LEFT_RIGHT".into(),
            enabled: true,
            source: PathBuf::new(),
        };
        let t = placement_transform(&p);
        let schematic = IVec3::new(2, 0, 1);
        let world = t.apply_pos(schematic);
        let area_min = IVec3::new(90, 60, -30);
        let inv = t.inverse();
        let expected = Transform::new(inv.rotation, inv.mirror, inv.offset + inv.orient_pos(area_min));
        assert_eq!(expected.apply_pos(world - area_min), schematic);
    }
}
