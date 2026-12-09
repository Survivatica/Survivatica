//! Progress: compare the full build with what is already built in survival —
//! a Litematica capture, or the world save itself (read-only, refreshed on
//! demand or live) — show what is built / left, and keep only what is left.

mod journal;
#[cfg(test)]
mod tests;
mod view;
mod world;

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, RichText};
use glam::IVec3;
use litestudio_compare::{
    AlignmentCandidate, CompareOptions, Comparison, Mirror, PropertyFilter, Rotation, Transform, compare,
    find_alignment, remaining_structure,
};
use litestudio_schematic::{BlockBox, Litematic, Structure};

use super::{Action, PageContext};
use crate::jobs::Job;
use crate::notifications::Level;
use crate::theme::{self, color, format_count};
use crate::viewport::OverlayBox;
use crate::{dialogs, icons};
pub use journal::legacy_journal_path;
use journal::{Delta, ReadInfo, Session, Trigger};
pub use view::ViewMode;
use view::{LABEL_PREFIX, PLANNED_TINT, view_structure};
use world::{Reading, WorldSource};

/// Schematic → world placement, from the capture → schematic transform of a
/// world area whose corner is `area_min`.
fn placement_of(capture_to_base: &Transform, area_min: IVec3) -> Transform {
    let inv = capture_to_base.inverse();
    Transform::new(inv.rotation, inv.mirror, inv.offset + area_min)
}

/// Wrong blocks drawn as red boxes at most (more would clutter the view).
const MAX_WRONG_BOXES: usize = 3000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Volatile,
    Exact,
    BlockOnly,
}

impl Mode {
    fn filter(self) -> PropertyFilter {
        match self {
            Mode::Volatile => PropertyFilter::IgnoreVolatile,
            Mode::Exact => PropertyFilter::Exact,
            Mode::BlockOnly => PropertyFilter::BlockOnly,
        }
    }
}

/// Where what is built comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceKind {
    World,
    Capture,
}

/// What is built, as a structure to compare with the document.
struct Capture {
    /// Changes whenever the content changes (new file, world refresh).
    id: u64,
    source: SourceKind,
    label: String,
    structure: Arc<Structure>,
}

/// Inputs of a comparison, to know when to recompute.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Key {
    revision: u64,
    capture: u64,
    transform: Transform,
    mode: Mode,
}

/// What the viewer shows, to know when to send it again.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shown {
    key: Key,
    view: ViewMode,
    include_wrong: bool,
}

/// A world reading whose comparison is awaited, to record it.
struct PendingRecord {
    capture: u64,
    info: ReadInfo,
}

pub struct ProgressTool {
    source: SourceKind,
    next_capture: u64,
    dialog: Option<Job<Option<PathBuf>>>,
    loading: Option<Job<(PathBuf, Arc<Structure>)>>,
    capture: Option<Capture>,
    world: WorldSource,
    align_job: Option<Job<Vec<AlignmentCandidate>>>,
    candidates: Vec<AlignmentCandidate>,
    /// The position comes from a Litematica placement.
    from_placement: bool,
    transform: Option<Transform>,
    mode: Mode,
    include_wrong: bool,
    compare_job: Option<(Key, Job<Comparison>)>,
    result: Option<(Key, Arc<Comparison>)>,
    preview: bool,
    view: ViewMode,
    show_wrong: bool,
    /// What was last sent to the viewer.
    shown: Option<Shown>,
    /// The remaining structure being exported, taken when the dialog opened.
    export_dialog: Option<(Arc<Structure>, Job<Option<PathBuf>>)>,
    export_write: Option<Job<PathBuf>>,
    pending_record: Option<PendingRecord>,
    /// Last recorded comparison (to tell what changed since).
    recorded: Option<(Key, Arc<Comparison>)>,
    session: Option<Session>,
    last_delta: Option<Delta>,
    errors: Vec<String>,
}

impl Default for ProgressTool {
    fn default() -> Self {
        Self {
            source: SourceKind::World,
            next_capture: 1,
            dialog: None,
            loading: None,
            capture: None,
            world: WorldSource::default(),
            align_job: None,
            candidates: Vec::new(),
            from_placement: false,
            transform: None,
            mode: Mode::Volatile,
            include_wrong: true,
            compare_job: None,
            result: None,
            preview: false,
            view: ViewMode::Everything,
            show_wrong: true,
            shown: None,
            export_dialog: None,
            export_write: None,
            pending_record: None,
            recorded: None,
            session: None,
            last_delta: None,
            errors: Vec::new(),
        }
    }
}

impl ProgressTool {
    #[cfg(test)]
    pub fn load_capture_for_test(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.load_capture(ctx, path);
    }

    /// Load `path` as the survival capture (chosen in the dialog, or dropped
    /// on the page): a .litematic, or a world folder.
    pub fn load_capture(&mut self, ctx: &egui::Context, path: PathBuf) {
        if path.is_dir() {
            self.source = SourceKind::World;
            self.world.open_path(ctx, path);
            return;
        }
        self.source = SourceKind::Capture;
        self.loading = Some(Job::spawn("Loading the capture", ctx, move |_| {
            let lit = Litematic::read(&path).map_err(|e| format!("cannot read: {e}"))?;
            let s = Structure::from_litematic(&lit).map_err(|e| e.to_string())?;
            Ok((path, Arc::new(s)))
        }));
    }

    /// Show what is left of a project's build, read from its world.
    pub fn follow(&mut self, ctx: &egui::Context, link: &litestudio_store::Link, schematic: PathBuf) {
        const ROTATIONS: [&str; 4] = ["NONE", "CLOCKWISE_90", "CLOCKWISE_180", "COUNTERCLOCKWISE_90"];
        let placement = litestudio_world::litematica::Placement {
            name: "Project".into(),
            schematic,
            origin: IVec3::from_array(link.origin),
            rotation: ROTATIONS[usize::from(link.quarter_turns % 4)].into(),
            mirror: link.mirror.clone(),
            enabled: true,
            source: PathBuf::new(),
        };
        let dimension = litestudio_world::Dimension::from_id(&link.dimension).unwrap_or_default();
        self.source = SourceKind::World;
        self.view = ViewMode::Remaining;
        self.preview = true;
        self.world.follow(ctx, link.world_path.clone(), dimension, placement);
    }

    /// Where the build stands in the world read, as a project link (from
    /// the alignment found and the area read).
    fn link(&self, cmp: &Comparison) -> Option<litestudio_store::Link> {
        let world = self.world.world.as_ref()?;
        let area = self.world.area_bounds()?;
        let t = placement_of(&cmp.transform, area.min);
        Some(litestudio_store::Link {
            world_path: world.root.clone(),
            world_name: world.name.clone(),
            dimension: self.world.dimension.id().into(),
            origin: t.offset.to_array(),
            quarter_turns: t.rotation.quarter_turns(),
            mirror: match t.mirror {
                Mirror::X => "FRONT_BACK",
                Mirror::Z => "LEFT_RIGHT",
                Mirror::None => "NONE",
            }
            .into(),
            source: "manual".into(),
            linked_at: litestudio_store::now_ms(),
        })
    }

    /// Read `world` around `center`, as the page would after choosing it.
    #[cfg(test)]
    pub fn read_world_for_test(&mut self, ctx: &egui::Context, base: &Structure, world: PathBuf, center: IVec3) {
        self.source = SourceKind::World;
        self.world.use_world_for_test(&world, center, 16);
        self.world.start_read_for_test(ctx, base);
    }

    #[cfg(test)]
    pub fn refresh_for_test(&mut self, ctx: &egui::Context) {
        self.world.refresh(ctx, Trigger::Manual);
    }

    #[cfg(test)]
    pub fn show_for_test(&mut self, view: ViewMode) {
        self.view = view;
        self.preview = true;
    }

    #[cfg(test)]
    pub fn is_busy_for_test(&self) -> bool {
        self.dialog.is_some()
            || self.loading.is_some()
            || self.align_job.is_some()
            || self.compare_job.is_some()
            || self.world.is_busy()
    }

    fn options(&self) -> CompareOptions {
        CompareOptions { ignore: self.mode.filter() }
    }

    /// Inputs of the comparison the page should show now.
    fn current_key(&self, revision: u64) -> Option<Key> {
        Some(Key { revision, capture: self.capture.as_ref()?.id, transform: self.transform?, mode: self.mode })
    }

    /// The comparison, only if it matches the current document, capture,
    /// alignment and mode (an older one would act on other blocks).
    fn current(&self, revision: u64) -> Option<&Arc<Comparison>> {
        let key = self.current_key(revision)?;
        self.result.as_ref().filter(|(k, _)| *k == key).map(|(_, c)| c)
    }

    /// The latest comparison for the current document, alignment and mode,
    /// possibly of the previous reading of the world while the new one is
    /// being compared (so the page does not flicker on every refresh).
    fn latest(&self, revision: u64) -> Option<&Arc<Comparison>> {
        let key = self.current_key(revision)?;
        self.result
            .as_ref()
            .filter(|(k, _)| k.revision == key.revision && k.transform == key.transform && k.mode == key.mode)
            .map(|(_, c)| c)
    }

    fn remaining(&self, base: &Structure, revision: u64) -> Option<Structure> {
        Some(remaining_structure(base, self.current(revision)?, self.include_wrong))
    }

    fn set_capture(&mut self, source: SourceKind, label: String, structure: Arc<Structure>) -> u64 {
        let id = self.next_capture;
        self.next_capture += 1;
        self.capture = Some(Capture { id, source, label, structure });
        id
    }

    /// Called every frame whatever the page: background jobs go on (and the
    /// live refresh too).
    pub fn tick(&mut self, cx: &mut PageContext) {
        self.poll(cx);
        for e in std::mem::take(&mut self.errors) {
            cx.notify(Level::Error, e);
        }
    }

    /// Wrong blocks as red boxes, while our preview is shown.
    pub fn overlays(&self, cx: &PageContext) -> Vec<OverlayBox> {
        let Some(doc) = cx.doc else { return Vec::new() };
        let ours = doc.preview.as_ref().is_some_and(|p| p.label.starts_with(LABEL_PREFIX));
        let Some(cmp) = self.latest(doc.revision).filter(|_| self.preview && ours && self.show_wrong) else {
            return Vec::new();
        };
        let base = doc.structure();
        cmp.wrong
            .iter()
            .take(MAX_WRONG_BOXES)
            .map(|&i| {
                let p = base.positions[i as usize];
                OverlayBox { bounds: BlockBox::new(p, p + IVec3::ONE), color: [1.0, 0.25, 0.2, 1.0] }
            })
            .collect()
    }

    fn poll(&mut self, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        if self.world.take_want_read()
            && let Err(e) = self.world.start_read(&cx.ctx, doc.structure())
        {
            cx.notify(Level::Error, e);
        }
        if let Some(r) = self.dialog.as_mut().and_then(Job::poll) {
            self.dialog = None;
            if let Ok(Some(path)) = r {
                self.load_capture(&cx.ctx, path);
            }
        }
        if let Some(r) = self.loading.as_mut().and_then(Job::poll) {
            self.loading = None;
            match r {
                Ok((path, s)) => {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.set_capture(SourceKind::Capture, name, s);
                    self.pending_record = None;
                    self.start_alignment(cx, None);
                }
                Err(e) => cx.notify(Level::Error, e),
            }
        }
        if let Some(reading) = self.world.poll(&cx.ctx, &mut self.errors) {
            self.on_reading(cx, reading);
        }
        if let Some(r) = self.align_job.as_mut().and_then(Job::poll) {
            self.align_job = None;
            match r {
                Ok(c) if !c.is_empty() => {
                    self.transform = Some(c[0].transform);
                    self.candidates = c;
                }
                Ok(_) => cx.notify(Level::Error, "Cannot align: no blocks in common found"),
                Err(e) => cx.notify(Level::Error, e),
            }
        }
        if let Some(r) = self.compare_job.as_mut().and_then(|(_, j)| j.poll()) {
            let (key, _) = self.compare_job.take().expect("polled above");
            match r {
                Ok(c) => {
                    let c = Arc::new(c);
                    if let Some(entry) = self.record(doc.structure(), doc.path.as_path(), key, &c) {
                        cx.push(Action::LogEvent("world_progress", entry));
                    }
                    self.result = Some((key, c));
                }
                Err(e) => cx.notify(Level::Error, e),
            }
        }
        // Recompute when the inputs changed.
        if let (Some(key), Some(capture)) = (self.current_key(doc.revision), &self.capture) {
            let up_to_date = self.result.as_ref().is_some_and(|(k, _)| *k == key);
            if !up_to_date && self.compare_job.is_none() {
                let (base, capture, options) = (doc.structure().clone(), capture.structure.clone(), self.options());
                let t = key.transform;
                let job = Job::spawn("Comparison", &cx.ctx, move |_| Ok(compare(&base, &capture, &t, &options)));
                self.compare_job = Some((key, job));
            }
        }
        if let Some(r) = self.export_dialog.as_mut().and_then(|(_, j)| j.poll()) {
            let (remaining, _) = self.export_dialog.take().expect("polled above");
            if let Ok(Some(path)) = r {
                let names: Vec<String> = doc.regions.iter().map(|r| r.name.clone()).collect();
                self.export_write = Some(Job::spawn("Exporting what's left", &cx.ctx, move |_| {
                    crate::document::write_litematic(&remaining, &names, path, false)
                }));
            }
        }
        if let Some(r) = self.export_write.as_mut().and_then(Job::poll) {
            self.export_write = None;
            match r {
                Ok(p) => cx.notify(Level::Success, format!("Left to build saved: {}", p.display())),
                Err(e) => cx.notify(Level::Error, e),
            }
        }
        // While our preview is on screen, keep it in line with new readings
        // (live refresh), even from another page.
        let on_screen = self.shown.is_some_and(|s| doc.preview.as_ref().is_some_and(|p| p.label == s.view.label()));
        if on_screen {
            self.sync_preview(cx);
        }
    }

    /// A reading of the world arrived.
    fn on_reading(&mut self, cx: &mut PageContext, r: Reading) {
        let label = self.world.world.as_ref().map_or_else(|| "World".to_owned(), |w| w.name.clone());
        let id = self.set_capture(SourceKind::World, label, r.structure);
        if let (Some(w), Some(area)) = (&self.world.world, self.world.area_bounds()) {
            self.pending_record = Some(PendingRecord {
                capture: id,
                info: ReadInfo {
                    world: w.root.clone(),
                    world_name: w.name.clone(),
                    dimension: self.world.dimension.label(),
                    area_min: area.min.to_array(),
                    area_size: area.size().to_array(),
                    chunks_reread: r.report.reread,
                    read_time: r.report.duration,
                    trigger: r.trigger,
                },
            });
        }
        if r.new_area {
            self.session = None;
            self.recorded = None;
            self.last_delta = None;
            self.start_alignment(cx, r.expected);
        }
    }

    /// Record a comparison of a world reading in the session; returns the
    /// journal entry to keep, if any.
    fn record(
        &mut self,
        base: &Structure,
        schematic: &std::path::Path,
        key: Key,
        cmp: &Arc<Comparison>,
    ) -> Option<serde_json::Value> {
        let pending = self.pending_record.take_if(|p| p.capture == key.capture)?;
        // Same base, alignment and mode as the last record: what changed since.
        let comparable = self
            .recorded
            .as_ref()
            .filter(|(k, _)| k.revision == key.revision && k.transform == key.transform && k.mode == key.mode);
        let delta = comparable.map(|(_, prev)| journal::delta(base, &prev.built, &cmp.built));
        let unchanged = comparable.is_some_and(|(_, prev)| prev.stats == cmp.stats)
            && delta.as_ref().is_some_and(|d| d.placed.is_empty() && d.removed.is_empty());
        match (&mut self.session, &delta) {
            (Some(s), Some(d)) => {
                s.readings += 1;
                s.placed += u64::from(d.placed_total());
                s.removed += u64::from(d.removed_total());
                if d.placed_total() + d.removed_total() > 0 {
                    s.last_change = Some(std::time::Instant::now());
                }
            }
            _ => self.session = Some(Session::new(&cmp.stats)),
        }
        let entry = (!(unchanged && pending.info.trigger == Trigger::Live))
            .then(|| journal::entry(schematic, &pending.info, cmp, delta.as_ref()));
        if delta.as_ref().is_some_and(|d| !d.placed.is_empty() || !d.removed.is_empty()) {
            self.last_delta = delta;
        }
        self.recorded = Some((key, cmp.clone()));
        entry
    }

    /// Find how the capture sits on the document: from a known transform
    /// (Litematica placement), else automatically.
    fn start_alignment(&mut self, cx: &mut PageContext, expected: Option<Transform>) {
        let (Some(doc), Some(capture)) = (cx.doc, &self.capture) else { return };
        let (base, capture, options) = (doc.structure().clone(), capture.structure.clone(), self.options());
        self.candidates.clear();
        self.transform = None;
        self.result = None;
        self.from_placement = expected.is_some();
        self.align_job = Some(match expected {
            Some(t) => Job::spawn("Checking the placement", &cx.ctx, move |_| {
                let s = compare(&base, &capture, &t, &options).stats;
                let progress_blocks = capture.block_count();
                let score = s.built as f32 / base.block_count().min(progress_blocks).max(1) as f32;
                Ok(vec![AlignmentCandidate { transform: t, matches: s.built, progress_blocks, score }])
            }),
            None => Job::spawn("Aligning", &cx.ctx, move |job| {
                Ok(find_alignment(&base, &capture, &options, job.cancel_flag()))
            }),
        });
    }

    pub fn panel(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.label(
                RichText::new(
                    "Compares the schematic with what is already built in survival, to see what is done and \
                     what is left to do.",
                )
                .color(color::TEXT_DIM)
                .size(12.5),
            );
            ui.add_space(8.0);

            // 1. Source
            theme::section_title(ui, icons::FOLDER_OPEN, "1. What is built");
            theme::card(ui, |ui| {
                theme::segmented(
                    ui,
                    &mut self.source,
                    &[(SourceKind::World, "World save"), (SourceKind::Capture, "Litematica capture")],
                );
                ui.add_space(6.0);
                match self.source {
                    SourceKind::World => {
                        self.world.ui(ui, &cx.ctx, doc.structure(), &doc.path, &mut self.errors);
                    }
                    SourceKind::Capture => self.capture_ui(ui, cx),
                }
            });
            // The results shown belong to the source selected.
            let Some(capture) = self.capture.as_ref().filter(|c| c.source == self.source) else { return };
            let capture_blocks = capture.structure.block_count();
            let capture_label = capture.label.clone();
            let world_source = capture.source == SourceKind::World;

            // 2. Alignment
            ui.add_space(10.0);
            theme::section_title(ui, icons::TARGET, "2. Alignment");
            theme::card(ui, |ui| {
                ui.label(
                    RichText::new(format!("{capture_label}: {} blocks", format_count(capture_blocks as u64)))
                        .color(color::TEXT_FAINT)
                        .size(11.5),
                );
                if self.align_job.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Looking for the build's position…");
                    });
                    return;
                }
                if self.candidates.is_empty() {
                    if ui.button(format!("{}  Run automatic alignment again", icons::ARROWS_CLOCKWISE)).clicked() {
                        self.start_alignment(cx, None);
                    }
                    return;
                }
                let how = if self.from_placement {
                    Found::Placement
                } else if world_source {
                    Found::World
                } else {
                    Found::Capture
                };
                alignment_ui(ui, &self.candidates, &mut self.transform, how);
                if self.from_placement
                    && ui.small_button(format!("{}  Align automatically instead", icons::MAGIC_WAND)).clicked()
                {
                    self.start_alignment(cx, None);
                }
            });

            // 3. Result
            ui.add_space(10.0);
            theme::section_title(ui, icons::FLAG_CHECKERED, "3. Progress");
            theme::card(ui, |ui| {
                if world_source {
                    self.world.refresh_ui(ui, &cx.ctx);
                    ui.add_space(4.0);
                }
                ui.horizontal(|ui| {
                    ui.label("Compare");
                    egui::ComboBox::from_id_salt("compare-mode")
                        .selected_text(match self.mode {
                            Mode::Volatile => "the block and its orientation",
                            Mode::Exact => "the exact state",
                            Mode::BlockOnly => "the block type only",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.mode,
                                Mode::Volatile,
                                "the block and its orientation (recommended)",
                            )
                            .on_hover_text(
                                "Ignores what the game changes on its own: powered redstone, growth, connections…",
                            );
                            ui.selectable_value(&mut self.mode, Mode::Exact, "the exact state");
                            ui.selectable_value(&mut self.mode, Mode::BlockOnly, "the block type only");
                        });
                });
                let Some((key, cmp)) = &self.result else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Comparing…");
                    });
                    return;
                };
                if Some(*key) != self.current_key(doc.revision) {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Updating…").color(color::TEXT_DIM));
                    });
                }
                let s = &cmp.stats;
                ui.add_space(4.0);
                ui.label(RichText::new(format!("{:.1}% built", s.completion)).size(22.0).strong());
                theme::meter(ui, s.completion / 100.0, color::ACCENT);
                ui.add_space(4.0);
                theme::kv(ui, "Already built", format_count(s.built as u64));
                theme::kv(ui, "Left to build", format_count(s.remaining as u64));
                theme::kv(
                    ui,
                    "Wrong blocks (to replace)",
                    RichText::new(format_count(s.wrong as u64)).color(if s.wrong > 0 {
                        color::ERROR
                    } else {
                        color::TEXT
                    }),
                );
                theme::kv(ui, "Extra blocks", format_count(s.extra as u64));
                if s.outside_capture > 0 {
                    ui.label(
                        RichText::new(format!(
                            "{} remaining blocks are outside the area read: they may already be built.",
                            format_count(s.outside_capture as u64)
                        ))
                        .color(color::WARNING)
                        .size(12.0),
                    );
                }
                if world_source {
                    session_ui(ui, self.session.as_ref(), self.last_delta.as_ref(), s);
                }
            });

            // 4. View and actions.
            let Some(cmp) = self.latest(doc.revision).cloned() else { return };
            let follow_link = if world_source { self.link(&cmp) } else { None };
            ui.add_space(10.0);
            theme::section_title(ui, icons::EYE, "4. View");
            theme::card(ui, |ui| {
                ui.add_enabled_ui(!cx.busy, |ui| {
                    ui.toggle_value(&mut self.preview, format!("{}  Show in the 3D view", icons::EYE));
                });
                let changed = ui
                    .horizontal(|ui| {
                        theme::segmented(
                            ui,
                            &mut self.view,
                            &[
                                (ViewMode::Built, "Built"),
                                (ViewMode::Everything, "Everything"),
                                (ViewMode::Remaining, "Left to build"),
                            ],
                        )
                    })
                    .inner;
                // Choosing what to see means seeing it.
                if changed && !cx.busy {
                    self.preview = true;
                }
                ui.label(
                    RichText::new(match self.view {
                        ViewMode::Built => "Only the blocks already placed correctly.",
                        ViewMode::Everything => "The whole build: blocks still to place are tinted blue.",
                        ViewMode::Remaining => "Only what is left to place.",
                    })
                    .color(color::TEXT_FAINT)
                    .size(12.0),
                );
                ui.checkbox(&mut self.show_wrong, "Outline wrong blocks in red")
                    .on_hover_text("Blocks that differ from the schematic: they must be broken and placed again.");
                if self.preview && self.show_wrong && cmp.wrong.len() > MAX_WRONG_BOXES {
                    ui.label(
                        RichText::new(format!("The first {MAX_WRONG_BOXES} wrong blocks are outlined."))
                            .color(color::TEXT_FAINT)
                            .size(12.0),
                    );
                }
                ui.checkbox(&mut self.include_wrong, "Count wrong blocks as left to build")
                    .on_hover_text("They will have to be broken and placed again.");
            });

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(!cx.busy, |ui| {
                    if theme::primary_button(ui, format!("{}  Keep only what's left", icons::CHECKS))
                        .on_hover_text(
                            "Replaces the schematic with what is left to build (can be undone). You can then split it.",
                        )
                        .clicked()
                        && let Some(rest) = self.remaining(doc.structure(), doc.revision)
                    {
                        let label = format!("Removed already built blocks ({})", format_count(cmp.stats.built as u64));
                        cx.push(Action::Edit { label, kind: "progress", structure: Arc::new(rest) });
                        self.preview = false;
                        self.shown = None;
                    }
                });
                if let Some(link) = follow_link.clone()
                    && ui
                        .button(format!("{}  Follow as a project", icons::KANBAN))
                        .on_hover_text(
                            "Start a project for this schematic, linked to this place in the world: its progress \
                             is then recorded while the app runs",
                        )
                        .clicked()
                {
                    cx.push(Action::FollowAsProject(Box::new(link)));
                }
                if ui
                    .add_enabled(
                        self.export_dialog.is_none() && self.export_write.is_none(),
                        egui::Button::new(format!("{}  Export what's left…", icons::FLOPPY_DISK)),
                    )
                    .clicked()
                    && let Some(rest) = self.remaining(doc.structure(), doc.revision)
                {
                    let stem = doc.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    let dialog = dialogs::save_schematic(&cx.ctx, format!("{stem}_remaining.litematic"));
                    self.export_dialog = Some((Arc::new(rest), dialog));
                }
            });
        });
        self.sync_preview(cx);
    }

    fn capture_ui(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        match self.capture.as_ref().filter(|c| c.source == SourceKind::Capture) {
            Some(c) => {
                ui.label(RichText::new(&c.label).strong());
            }
            None => {
                ui.label(
                    RichText::new("Save the area in game with Litematica (even with terrain around it), then load it here or drag and drop the file onto the window.")
                        .color(color::TEXT_DIM)
                        .size(12.5),
                );
            }
        }
        ui.horizontal(|ui| {
            let label = if self.capture.is_some() { "Change…" } else { "Load the capture…" };
            if ui
                .add_enabled(self.loading.is_none(), egui::Button::new(format!("{}  {label}", icons::FOLDER_OPEN)))
                .clicked()
                && self.dialog.is_none()
            {
                self.dialog = Some(dialogs::open_schematic(&cx.ctx));
            }
            if self.loading.is_some() {
                ui.spinner();
            }
        });
    }

    /// Keep the viewer's preview in line with the toggle, the view mode and
    /// the current comparison.
    fn sync_preview(&mut self, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        let ours = doc.preview.as_ref().is_some_and(|p| p.label.starts_with(LABEL_PREFIX));
        let sent = self.shown.is_some_and(|s| doc.preview.as_ref().is_some_and(|p| p.label == s.view.label()));
        // Closed from the banner, or another preview took over.
        if self.shown.is_some() && !sent && !cx.busy {
            self.preview = false;
            self.shown = None;
        }
        if cx.busy {
            return;
        }
        let want = self
            .current_key(doc.revision)
            .filter(|_| self.preview && self.current(doc.revision).is_some())
            .map(|key| Shown { key, view: self.view, include_wrong: self.include_wrong });
        match want {
            Some(w) if self.shown != Some(w) => {
                let Some(cmp) = self.current(doc.revision) else { return };
                let v = view_structure(doc.structure(), cmp, w.view, w.include_wrong);
                let (label, structure) = (w.view.label(), Arc::new(v.structure));
                cx.push(match v.tint_from {
                    Some(tint_from) => Action::PreviewTinted { label, structure, tint_from, color: PLANNED_TINT },
                    None => Action::Preview(Some((label, structure))),
                });
                self.shown = Some(w);
            }
            None if !self.preview && ours => {
                cx.push(Action::Preview(None));
                self.shown = None;
            }
            _ => {}
        }
    }
}

/// Progress during this session: pace and estimate.
fn session_ui(
    ui: &mut egui::Ui,
    session: Option<&Session>,
    delta: Option<&Delta>,
    s: &litestudio_compare::CompareStats,
) {
    let Some(session) = session else { return };
    ui.add_space(6.0);
    ui.label(RichText::new(format!("{}  This session", icons::CHART_LINE_UP)).strong());
    let elapsed = session.started.elapsed().as_secs();
    let net = s.built as i64 - session.start_built as i64;
    theme::kv(
        ui,
        "Built since the start",
        format!("{}{} in {}", if net >= 0 { "+" } else { "" }, net, world_duration(elapsed)),
    );
    if session.removed > 0 {
        theme::kv(ui, "Placed / removed", format!("{} / {}", session.placed, session.removed));
    }
    if let Some(rate) = session.rate_per_hour(s.built) {
        theme::kv(ui, "Pace", format!("{} blocks/h", format_count(rate.round() as u64)));
        let left = s.remaining + s.wrong;
        if left > 0 {
            let secs = (left as f64 / rate * 3600.0) as u64;
            theme::kv(ui, "Left at this pace", world_duration(secs));
        }
    }
    if let Some(d) = delta {
        let mut top: Vec<(&String, &u32)> = d.placed.iter().collect();
        top.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        if !top.is_empty() {
            let list: Vec<String> =
                top.iter().take(4).map(|(id, n)| format!("{} {}", n, super::short_id(id))).collect();
            ui.label(RichText::new(format!("Last placed: {}", list.join(", "))).color(color::TEXT_FAINT).size(11.5));
        }
    }
}

fn world_duration(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs} s"),
        60..3600 => format!("{} min", secs / 60),
        _ => format!("{} h {:02} min", secs / 3600, secs % 3600 / 60),
    }
}

/// Where the alignment comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    /// Automatic, on a Litematica capture.
    Capture,
    /// Automatic, on an area of the world.
    World,
    /// From a Litematica placement.
    Placement,
}

/// How good a candidate is: for a capture, the share of its blocks that land
/// on the same block in the base; for a world area (mostly terrain), the
/// share of the schematic found.
fn share(c: &AlignmentCandidate, how: Found) -> f32 {
    match how {
        Found::Capture => c.matches as f32 / c.progress_blocks.max(1) as f32,
        Found::World | Found::Placement => c.score,
    }
}

/// Another candidate this close to the best one makes the choice ambiguous
/// (symmetric builds).
const AMBIGUOUS: f32 = 0.75;

/// The position found, how sure it is, alternatives only when they are
/// credible, and a manual adjustment.
fn alignment_ui(ui: &mut egui::Ui, candidates: &[AlignmentCandidate], transform: &mut Option<Transform>, how: Found) {
    let Some(best) = candidates.first() else { return };
    let Some(t) = transform.as_mut() else { return };
    let rivals: Vec<&AlignmentCandidate> =
        candidates.iter().skip(1).filter(|c| share(c, how) >= share(best, how) * AMBIGUOUS).collect();
    let current = candidates.iter().find(|c| c.transform == *t);
    let (glyph, tone, verdict) = match current {
        Some(_) if how == Found::Placement => (icons::CHECK_CIRCLE, color::ACCENT, "Position from Litematica"),
        // A world area is checked against what is built: little is normal early on.
        Some(_) if how == Found::World && rivals.is_empty() => (icons::CHECK_CIRCLE, color::ACCENT, "Position found"),
        Some(c) if rivals.is_empty() && share(c, how) >= 0.3 => (icons::CHECK_CIRCLE, color::ACCENT, "Position found"),
        Some(_) if !rivals.is_empty() => (icons::WARNING, color::WARNING, "Position to confirm"),
        Some(_) => (icons::WARNING, color::WARNING, "Few blocks in common"),
        None => (icons::PENCIL_SIMPLE, color::INFO, "Position adjusted by hand"),
    };
    ui.horizontal(|ui| {
        ui.label(theme::icon(glyph, 20.0).color(tone));
        ui.label(RichText::new(verdict).strong().size(15.0));
        if let Some(c) = current {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let hint = match how {
                    Found::Capture => {
                        "Share of the capture's blocks that land on the same block in the schematic. Under 100% \
                         is normal: the capture also contains the terrain around it and what isn't finished yet."
                    }
                    Found::World | Found::Placement => {
                        "Share of the schematic's blocks found in place in the world at this position."
                    }
                };
                theme::badge(ui, format!("{:.0}% in common", share(c, how) * 100.0), tone).on_hover_text(hint);
            });
        }
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let rotation = match t.rotation {
            Rotation::R0 => "0°",
            Rotation::R90 => "90°",
            Rotation::R180 => "180°",
            Rotation::R270 => "270°",
        };
        let mirror = match t.mirror {
            Mirror::None => "no mirror",
            Mirror::X => "mirror X",
            Mirror::Z => "mirror Z",
        };
        theme::chip(ui, icons::ARROWS_CLOCKWISE, &format!("rotation {rotation}"), false);
        theme::chip(ui, icons::FLIP_HORIZONTAL, mirror, false);
        theme::chip(ui, icons::MAP_PIN, &format!("offset {} {} {}", t.offset.x, t.offset.y, t.offset.z), false);
    });
    if !rivals.is_empty() {
        ui.add_space(6.0);
        ui.label(
            RichText::new("Another position is almost as good (symmetric build?): choose the right one.")
                .color(color::WARNING)
                .size(12.5),
        );
        for c in std::iter::once(best).chain(rivals.iter().copied()) {
            let text = format!("{}  ·  {:.0}%", c.transform.describe(), share(c, how) * 100.0);
            if ui.radio(*t == c.transform, text).clicked() {
                *t = c.transform;
            }
        }
    }
    ui.add_space(4.0);
    egui::CollapsingHeader::new(RichText::new("Adjust").color(color::TEXT_DIM)).id_salt("align-adjust").show(
        ui,
        |ui| {
            egui::Grid::new("align-grid").num_columns(2).spacing(egui::vec2(12.0, 6.0)).show(ui, |ui| {
                ui.label("Rotation");
                theme::segmented(
                    ui,
                    &mut t.rotation,
                    &[(Rotation::R0, "0°"), (Rotation::R90, "90°"), (Rotation::R180, "180°"), (Rotation::R270, "270°")],
                );
                ui.end_row();
                ui.label("Mirror");
                theme::segmented(ui, &mut t.mirror, &[(Mirror::None, "none"), (Mirror::X, "X"), (Mirror::Z, "Z")]);
                ui.end_row();
                for (axis, label) in [(0, "Offset X"), (1, "Offset Y"), (2, "Offset Z")] {
                    ui.label(label);
                    ui.horizontal(|ui| {
                        if ui.small_button("−").clicked() {
                            t.offset[axis] -= 1;
                        }
                        ui.add(egui::DragValue::new(&mut t.offset[axis]).speed(0.2));
                        if ui.small_button("+").clicked() {
                            t.offset[axis] += 1;
                        }
                    });
                    ui.end_row();
                }
            });
            if *t != best.transform
                && ui.small_button(format!("{}  Back to the position found", icons::ARROW_COUNTER_CLOCKWISE)).clicked()
            {
                *t = best.transform;
            }
        },
    );
}
