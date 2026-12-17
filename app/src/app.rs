//! Application shell: everything is organised around the 3D view. A navigation
//! rail picks the active tool, whose panel sits on the right of the viewport;
//! a toolbar holds file and history actions, a status bar shows what is under
//! the cursor and which view filters are active.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, Align, Layout, RichText, Vec2};
use eframe::egui_wgpu::RenderState;
use litestudio_render::NavMode;
use litestudio_schematic::{BlockBox, Structure};

use crate::document::{DocView, Document, Preview, Step, WorkFiles, WorkLink};
use crate::jobs::Job;
use crate::library::Library;
use crate::locator::Locator;
use crate::notifications::{Level, Notifications};
use crate::pages::{
    Action, InspectTool, Page, PageContext, ProgressTool, ProjectsPage, PruneTool, REPLACE_PREVIEW, ReplacePage,
    SettingsPage, SettingsSection, SplitTool, ViewFilters, home,
};
use crate::projects::NewProject;
use crate::resources::{self, IconKey, Resources};
use crate::settings::Settings;
use crate::theme::{self, color};
use crate::tracker::{self, Tracker};
use crate::viewport::{self, ViewPreset, Viewport3d};
use crate::{dialogs, icons};

/// Why a view is being (re)built in the background.
#[derive(PartialEq)]
enum ViewJob {
    /// Label, tool.
    Commit(String, &'static str),
    /// Steps back (negative) or forward in the history.
    Jump(isize),
    /// Label, and palette entries to tint from (see [`DocView::build_tinted`]).
    Preview(String, Option<(u32, [u8; 3])>),
    Rebake,
}

impl ViewJob {
    /// Changes the document's content: must not be replaced by another job.
    fn edits(&self) -> bool {
        matches!(self, ViewJob::Commit(..) | ViewJob::Jump(_))
    }
}

/// A view being built for one document (with the history step, for an edit).
struct ViewTask {
    kind: ViewJob,
    /// `Document::id` it was started for.
    doc: u64,
    job: Job<(DocView, Option<Step>)>,
}

/// A work being saved: the files in the background, then the database.
struct SaveTask {
    doc: u64,
    link: WorkLink,
    structure: Arc<Structure>,
    job: Job<crate::document::ItemTotals>,
}

/// What to open once the user has answered about unsaved changes.
enum OpenTarget {
    File(PathBuf),
    Work(String),
    /// A project's own copy of its schematic (and show what is left of it).
    Project(String, bool),
}

/// A file being written: for which document, with which content (and the
/// project to start with it).
struct ExportTask {
    doc: u64,
    structure: Arc<Structure>,
    project: Option<String>,
    job: Job<PathBuf>,
}

/// What a project's play session built so far, for its notifications.
#[derive(Default)]
struct SessionToast {
    placed: u64,
    removed: u64,
    last_change: Option<std::time::Instant>,
    last_toast: Option<std::time::Instant>,
}

/// A building session is announced at most this often.
const SESSION_TOAST_EVERY: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// A project being created: its files in the background, then its rows.
struct CreateTask {
    link: Option<litestudio_store::Link>,
    job: Job<litestudio_store::Project>,
}

/// New versions: the check at start-up, then the download.
#[derive(Default)]
struct Updater {
    check: Option<Job<Option<crate::update::Release>>>,
    available: Option<crate::update::Release>,
    install: Option<Job<PathBuf>>,
    /// Installed executable, waiting for a restart.
    installed: Option<PathBuf>,
    window: bool,
    /// The check was asked for by the user: say when there is nothing new.
    asked: bool,
}

/// A question that blocks until the user answers.
enum Confirm {
    /// Unsaved changes, then open this file or work.
    Open(OpenTarget),
    /// Unsaved changes, then quit.
    Quit,
}

pub struct LitestudioApp {
    gpu: RenderState,
    settings: Settings,
    page: Page,
    doc: Option<Document>,
    loading: Option<Job<Document>>,
    /// The file being loaded is a project's: the path to show for it.
    loading_project: Option<PathBuf>,
    /// ...and once loaded, show what is left of this project.
    loading_remaining: Option<String>,
    open_dialog: Option<Job<Option<PathBuf>>>,
    export_dialog: Option<Job<Option<PathBuf>>>,
    /// The export being chosen also starts a project.
    export_starts_project: bool,
    export_write: Option<ExportTask>,
    projects_page: ProjectsPage,
    thumbnails: crate::thumbnails::Thumbnails,
    tracker: Tracker,
    creating: Vec<CreateTask>,
    session_toasts: std::collections::HashMap<String, SessionToast>,
    work_save: Option<SaveTask>,
    library: Library,
    view_job: Option<ViewTask>,
    viewport: Viewport3d,
    filters: ViewFilters,
    layer_value: i32,
    resources: Resources,
    inspect: InspectTool,
    replace: ReplacePage,
    prune: PruneTool,
    split: SplitTool,
    progress: ProgressTool,
    settings_page: SettingsPage,
    /// Where the settings page goes back to.
    before_settings: Page,
    confirm: Option<Confirm>,
    show_help: bool,
    allow_close: bool,
    notifications: Notifications,
    locator: Option<Locator>,
    updater: Updater,
}

impl LitestudioApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        theme::install(&cc.egui_ctx);
        let gpu = cc.wgpu_render_state.clone().ok_or("wgpu rendering is not available")?;
        viewport::install_renderer(&gpu);
        let settings: Settings =
            cc.storage.and_then(|s| eframe::get_value::<Settings>(s, Settings::KEY)).unwrap_or_default().sanitized();
        cc.egui_ctx.set_zoom_factor(settings.ui_scale);
        let sources = if settings.flat_colours { Vec::new() } else { settings.resource_sources.clone() };
        // Tests (UI snapshots) never touch the user's data folder.
        let data_dir = if cfg!(test) {
            std::env::temp_dir().join(format!("survivatica-test-{}", litestudio_store::new_id()))
        } else {
            settings.data_dir.clone().unwrap_or_else(crate::library::default_dir)
        };
        let library = Library::open(&data_dir);
        let mut app = Self {
            gpu,
            resources: Resources::new(&cc.egui_ctx, sources),
            split: SplitTool::new(&settings),
            settings,
            page: Page::Home,
            doc: None,
            loading: None,
            loading_project: None,
            loading_remaining: None,
            open_dialog: None,
            export_dialog: None,
            export_starts_project: false,
            export_write: None,
            projects_page: ProjectsPage::default(),
            thumbnails: Default::default(),
            tracker: Tracker::default(),
            creating: Vec::new(),
            session_toasts: Default::default(),
            work_save: None,
            library,
            view_job: None,
            viewport: Viewport3d::default(),
            filters: ViewFilters::default(),
            layer_value: 0,
            inspect: InspectTool::default(),
            replace: ReplacePage::default(),
            prune: PruneTool::default(),
            progress: ProgressTool::default(),
            settings_page: SettingsPage::default(),
            before_settings: Page::Home,
            confirm: None,
            show_help: false,
            allow_close: false,
            notifications: Notifications::default(),
            locator: None,
            updater: Updater::default(),
        };
        if app.settings.check_updates {
            app.check_updates(&cc.egui_ctx, false);
        }
        if let Some(e) = app.library.error.clone() {
            app.notifications.push(Level::Error, e);
        }
        // Survivatica moved (or was updated elsewhere): point the .litematic
        // association at this executable again.
        if !cfg!(test)
            && let (Some(was), Some(exe)) = (app.settings.associated_exe.clone(), crate::file_assoc::current_exe())
            && was != exe
        {
            app.settings.associated_exe = Some(exe.clone());
            std::thread::spawn(move || {
                if let Err(e) = crate::file_assoc::register(&exe) {
                    log::warn!("file association: {e}");
                }
            });
        }
        app.apply_view_settings();
        // `litestudio file.litematic` opens the file directly.
        if let Some(path) = std::env::args_os().nth(1).map(PathBuf::from).filter(|p| is_litematic(p) && p.is_file()) {
            app.open(&cc.egui_ctx, path);
        }
        Ok(app)
    }

    /// Resources to bake with, and the generation tag the view will carry.
    fn bake_source(&self) -> (Option<Arc<litestudio_assets::ResourcePacks>>, u64) {
        if self.settings.flat_colours {
            (None, u64::MAX)
        } else {
            (self.resources.packs.clone(), self.resources.generation)
        }
    }

    fn apply_view_settings(&mut self) {
        let v = &mut self.viewport;
        v.settings.ambient_occlusion = self.settings.ambient_occlusion;
        v.controller.camera.fov_y = self.settings.fov_degrees.to_radians();
        v.controller.sensitivity = 0.005 * self.settings.mouse_sensitivity;
    }

    // ---------------------------------------------------------------- updates

    fn check_updates(&mut self, ctx: &egui::Context, asked: bool) {
        if self.updater.check.is_none() && self.updater.install.is_none() {
            self.updater.asked = asked;
            self.updater.check = Some(Job::spawn("Checking for updates", ctx, |_| crate::update::check()));
        }
    }

    fn poll_updates(&mut self) {
        let u = &mut self.updater;
        if let Some(r) = u.check.as_mut().and_then(Job::poll) {
            u.check = None;
            match r {
                Ok(Some(release)) => {
                    self.notifications.push(Level::Info, format!("Survivatica {} is available", release.version));
                    u.available = Some(release);
                }
                Ok(None) if u.asked => {
                    self.notifications.push(Level::Success, "Survivatica is up to date");
                }
                Ok(None) => {}
                // Offline at start-up is not worth a red toast.
                Err(e) if u.asked => self.notifications.push(Level::Error, e),
                Err(e) => log::info!("{e}"),
            }
        }
        if let Some(r) = u.install.as_mut().and_then(Job::poll) {
            u.install = None;
            match r {
                Ok(exe) => {
                    u.installed = Some(exe);
                    u.window = true;
                }
                Err(e) => self.notifications.push(Level::Error, e),
            }
        }
    }

    fn update_window(&mut self, ctx: &egui::Context) {
        let Some(release) = self.updater.available.clone() else { return };
        if !self.updater.window {
            return;
        }
        let mut open = true;
        let mut restart = None;
        egui::Window::new(format!("{}  Update", icons::DOWNLOAD_SIMPLE))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!("Survivatica {} is available", release.version)).strong().size(16.0),
                );
                ui.label(
                    RichText::new(format!("You are using version {}.", crate::update::CURRENT)).color(color::TEXT_DIM),
                );
                if !release.page.is_empty() {
                    ui.hyperlink_to("See what's new", &release.page);
                }
                ui.add_space(8.0);
                let u = &mut self.updater;
                if let Some(exe) = &u.installed {
                    ui.label(
                        RichText::new(format!("{}  Installed: restart to use it.", icons::CHECK_CIRCLE))
                            .color(color::ACCENT),
                    );
                    let dirty = self.doc.as_ref().is_some_and(Document::is_dirty);
                    ui.add_enabled_ui(!dirty, |ui| {
                        if theme::primary_button(ui, format!("{}  Restart now", icons::ARROWS_CLOCKWISE))
                            .on_disabled_hover_text("Save your changes first (Ctrl+S)")
                            .clicked()
                        {
                            restart = Some(exe.clone());
                        }
                    });
                } else if let Some(job) = &u.install {
                    ui.add(egui::ProgressBar::new(job.progress()).show_percentage().animate(true));
                    if ui.button("Cancel").clicked() {
                        job.cancel();
                    }
                } else {
                    let dev = cfg!(debug_assertions);
                    ui.add_enabled_ui(!dev, |ui| {
                        if theme::primary_button(ui, format!("{}  Download and install", icons::DOWNLOAD_SIMPLE))
                            .on_hover_text("Replaces this executable with the new version (the old one is removed at the next start-up)")
                            .on_disabled_hover_text("Not from a development build: use git pull")
                            .clicked()
                        {
                            let r = release.clone();
                            u.install = Some(Job::spawn("Update", ctx, move |job| {
                                crate::update::install(&r, job.cancel_flag(), &|p| job.set_progress(p))
                            }));
                        }
                    });
                }
            });
        if !open {
            self.updater.window = false;
        }
        if let Some(exe) = restart {
            match crate::update::restart(&exe) {
                Ok(()) => {
                    self.allow_close = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(e) => self.notifications.push(Level::Error, format!("couldn't restart: {e}")),
            }
        }
    }

    // ---------------------------------------------------------------- files

    /// Unsaved changes, or an edit still being applied.
    fn has_unsaved_changes(&self) -> bool {
        self.doc.as_ref().is_some_and(Document::is_dirty) || self.view_job.as_ref().is_some_and(|t| t.kind.edits())
    }

    fn request_open(&mut self, ctx: &egui::Context, target: OpenTarget) {
        if self.has_unsaved_changes() {
            self.confirm = Some(Confirm::Open(target));
        } else {
            self.open_target(ctx, target);
        }
    }

    fn open_target(&mut self, ctx: &egui::Context, target: OpenTarget) {
        match target {
            OpenTarget::File(path) => self.open(ctx, path),
            OpenTarget::Work(id) => self.open_work(ctx, &id),
            OpenTarget::Project(id, remaining) => self.open_project(ctx, &id, remaining),
        }
    }

    /// Open the schematic a project builds, shown under the file that was
    /// placed in the world (or the project's name).
    fn open_project(&mut self, ctx: &egui::Context, id: &str, remaining: bool) {
        let Some(store) = &self.library.store else { return };
        let Some(p) = self.library.projects.iter().find(|p| p.id == id) else { return };
        let target = store.project_target(id);
        if !target.is_file() {
            return self.notifications.push(Level::Error, format!("{}: the project's schematic is missing", p.name));
        }
        let name: String = p.name.chars().filter(|c| !"/\\:*?\"<>|".contains(*c)).collect();
        let shown = p.schematic_path.clone().unwrap_or_else(|| store.project_dir(id).join(format!("{name}.litematic")));
        self.open(ctx, target);
        self.loading_project = Some(shown);
        self.loading_remaining = remaining.then(|| id.to_owned());
    }

    fn open_work(&mut self, ctx: &egui::Context, id: &str) {
        let Some(store) = &self.library.store else { return };
        let loaded = (|| -> litestudio_store::Result<_> { Ok((store.work(id)?, store.work_steps(id)?)) })();
        let (work, infos) = match loaded {
            Ok((Some(w), steps)) => (w, steps),
            Ok((None, _)) => return self.notifications.push(Level::Error, "This work doesn't exist any more"),
            Err(e) => return self.notifications.push(Level::Error, e.to_string()),
        };
        let base = store.base_path(id);
        let paths: Vec<PathBuf> = infos.iter().map(|s| store.step_path(id, s.seq)).collect();
        if let Some(job) = &self.loading {
            job.cancel();
        }
        self.loading_project = None;
        self.loading_remaining = None;
        let (packs, generation) = self.bake_source();
        self.loading = Some(Job::spawn(format!("Loading {}", work.name), ctx, move |job| {
            Document::load_work(&work, infos, &base, &paths, packs.as_deref(), generation, job)
        }));
    }

    /// Save the document and its history as a work of the data folder.
    fn save_work(&mut self, ctx: &egui::Context) {
        if self.work_save.is_some() {
            return;
        }
        let Some(doc) = &self.doc else { return };
        let Some(store) = &self.library.store else {
            let why = self.library.error.clone().unwrap_or_else(|| "no data folder".into());
            return self.notifications.push(Level::Error, format!("Can't save: {why}"));
        };
        if self.view_job.as_ref().is_some_and(|t| t.kind.edits()) {
            return self.notifications.push(Level::Info, "A change is in progress: save again in a moment");
        }
        let link = match &doc.work {
            Some(w) => WorkLink { persisted: doc.steps().0.len(), saved_at: litestudio_store::now_ms(), ..w.clone() },
            None => WorkLink {
                id: litestudio_store::new_id(),
                name: doc.title(),
                created_at: litestudio_store::now_ms(),
                saved_at: litestudio_store::now_ms(),
                persisted: doc.steps().0.len(),
            },
        };
        let files: WorkFiles = doc.work_files(store, &link.id);
        let (base, current) = (doc.base.clone(), doc.structure().clone());
        let thumb = store.work_thumbnail(&link.id);
        let (packs, _) = self.bake_source();
        let job = Job::spawn("Saving", ctx, move |_| {
            files.write()?;
            // The preview shown on the home page (not worth failing the save).
            let colors = crate::projects::palette_colors(&current, packs.as_deref());
            let image = crate::projects::render_preview(&current, &colors);
            if let Err(e) = crate::projects::write_png(&thumb, &image, crate::projects::PREVIEW_SIZE) {
                log::warn!("work preview: {e}");
            }
            Ok(crate::document::item_totals(&base, &current))
        });
        self.work_save = Some(SaveTask { doc: doc.id, link, structure: doc.structure().clone(), job });
    }

    fn open(&mut self, ctx: &egui::Context, path: PathBuf) {
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        self.loading_project = None;
        self.loading_remaining = None;
        if let Some(job) = &self.loading {
            job.cancel();
        }
        let (packs, generation) = self.bake_source();
        self.loading = Some(Job::spawn(format!("Loading {}", file_name(&path)), ctx, move |job| {
            Document::load(&path, packs.as_deref(), generation, job)
        }));
    }

    fn start_view_job(&mut self, ctx: &egui::Context, kind: ViewJob, structure: Arc<Structure>) {
        let Some(doc) = self.doc.as_ref().map(|d| d.id) else { return };
        if kind.edits() && self.work_save.is_some() {
            self.notifications.push(Level::Info, "Saving: try again in a moment");
            return;
        }
        // An edit being applied is never replaced: it would be lost.
        if self.view_job.as_ref().is_some_and(|t| t.kind.edits()) {
            if kind.edits() {
                self.notifications.push(Level::Info, "A change is in progress: try again in a moment");
            }
            return;
        }
        let (packs, generation) = self.bake_source();
        let label = match &kind {
            ViewJob::Commit(l, _) | ViewJob::Preview(l, _) => l.clone(),
            ViewJob::Jump(-1) => "Undoing".into(),
            ViewJob::Jump(1) => "Redoing".into(),
            ViewJob::Jump(_) => "Going back in history".into(),
            ViewJob::Rebake => "Applying textures".into(),
        };
        let tint = match &kind {
            ViewJob::Preview(_, tint) => *tint,
            _ => None,
        };
        // An edit also computes its history step, from the content it replaces.
        let step_from = match &kind {
            ViewJob::Commit(l, tool) => self.doc.as_ref().map(|d| (l.clone(), *tool, d.structure().clone())),
            _ => None,
        };
        let job = Job::spawn(label, ctx, move |_| {
            let view = DocView::build_tinted(structure.clone(), packs.as_deref(), generation, tint)?;
            let step = step_from.map(|(label, tool, old)| Step::compute(label, tool, &old, &structure));
            Ok((view, step))
        });
        self.view_job = Some(ViewTask { kind, doc, job });
    }

    fn export(&mut self, ctx: &egui::Context, path: PathBuf, start_project: bool) {
        let Some(doc) = &self.doc else { return };
        if self.export_write.is_some() {
            return;
        }
        let structure = doc.structure().clone();
        let names: Vec<String> = doc.regions.iter().map(|r| r.name.clone()).collect();
        let content = structure.clone();
        // The file carries the project id: placed in a world, it is recognised.
        let project = start_project.then(litestudio_store::new_id);
        let id = project.clone();
        let job = Job::spawn("Export", ctx, move |_| {
            crate::document::write_litematic_stamped(&content, &names, path, true, id.as_deref())
        });
        self.export_write = Some(ExportTask { doc: doc.id, structure, project, job });
    }

    /// Start a project from the open document (`exported`: the file written
    /// for it, `id`: the id stamped in it). Its work is saved first, so the
    /// project keeps what was changed in Survivatica.
    fn start_project(
        &mut self,
        ctx: &egui::Context,
        id: Option<String>,
        exported: Option<PathBuf>,
        link: Option<litestudio_store::Link>,
    ) {
        if self.doc.as_ref().is_some_and(|d| d.work.is_none() || d.is_dirty()) {
            self.save_work(ctx);
        }
        let Some(doc) = &self.doc else { return };
        let Some(store) = &self.library.store else { return };
        let work_id =
            self.work_save.as_ref().map(|t| t.link.id.clone()).or_else(|| doc.work.as_ref().map(|w| w.id.clone()));
        let id = id.unwrap_or_else(litestudio_store::new_id);
        let structure = doc.structure().clone();
        let (packs, _) = self.bake_source();
        let new = NewProject {
            target_path: store.project_target(&id),
            preview_path: store.project_preview(&id),
            id,
            name: match &doc.work {
                Some(w) => w.name.clone(),
                None => doc.title(),
            },
            region_names: doc.regions.iter().map(|r| r.name.clone()).collect(),
            colors: Vec::new(),
            work: work_id.map(|w| (w, doc.steps().1 as u32)),
            schematic_path: exported,
            structure,
        };
        let job = Job::spawn("Starting the project", ctx, move |_| {
            let colors = crate::projects::palette_colors(&new.structure, packs.as_deref());
            crate::projects::prepare(NewProject { colors, ..new })
        });
        self.creating.push(CreateTask { link, job });
    }

    /// Follow a placement detected in a world as a new project.
    fn track_detected(&mut self, ctx: &egui::Context, key: &str) {
        let Some(d) = self.tracker.take_detected(key) else { return };
        let Some(store) = &self.library.store else { return };
        let id = litestudio_store::new_id();
        let (target_path, preview_path) = (store.project_target(&id), store.project_preview(&id));
        let (packs, _) = self.bake_source();
        let link = tracker::link_of(&d.placement, &d.world, d.dimension);
        let name = if d.placement.name.is_empty() { d.identity.name.clone() } else { d.placement.name.clone() };
        let file = d.placement.schematic.clone();
        let job = Job::spawn("Starting the project", ctx, move |_| {
            let lit = litestudio_schematic::Litematic::read(&file).map_err(|e| e.to_string())?;
            let structure = Arc::new(Structure::from_litematic(&lit).map_err(|e| e.to_string())?);
            let colors = crate::projects::palette_colors(&structure, packs.as_deref());
            crate::projects::prepare(NewProject {
                id,
                name,
                region_names: lit.regions.iter().map(|r| r.name.clone()).collect(),
                colors,
                work: None,
                schematic_path: Some(file),
                target_path,
                preview_path,
                structure,
            })
        });
        self.creating.push(CreateTask { link: Some(link), job });
    }

    fn poll_projects(&mut self, ctx: &egui::Context) {
        let mut i = 0;
        while i < self.creating.len() {
            let Some(result) = self.creating[i].job.poll() else {
                i += 1;
                continue;
            };
            let task = self.creating.remove(i);
            let Some(store) = &self.library.store else { continue };
            let saved = result.and_then(|p| {
                store.save_project(&p).map_err(|e| e.to_string())?;
                if let Some(l) = &task.link {
                    store.set_link(&p.id, Some(l)).map_err(|e| e.to_string())?;
                }
                Ok(p)
            });
            match saved {
                Ok(p) => {
                    self.library.log("project_start", serde_json::json!({"project": p.id, "blocks": p.total_blocks}));
                    self.library.refresh();
                    self.tracker.read_now(&p.id);
                    self.notifications.push(Level::Success, format!("Project started: {}", p.name));
                }
                Err(e) => self.notifications.push(Level::Error, format!("Couldn't start the project: {e}")),
            }
        }
        for event in self.tracker.tick(ctx, &mut self.library) {
            let (level, text) = match event {
                tracker::Event::Linked { project, world } => {
                    (Level::Success, format!("{project} found in {world}: followed from now on"))
                }
                tracker::Event::Detected(name) => {
                    (Level::Info, format!("{name} was placed in a world: follow it from the Projects page"))
                }
                tracker::Event::Progress { project, placed, removed } => {
                    // One toast when a session starts, then at most every few
                    // minutes, with the session's total so far.
                    let s = self.session_toasts.entry(project.clone()).or_default();
                    if s.last_change.is_none_or(|t| t.elapsed().as_millis() as i64 > litestudio_store::SESSION_GAP_MS) {
                        *s = SessionToast::default();
                    }
                    s.placed += placed;
                    s.removed += removed;
                    s.last_change = Some(std::time::Instant::now());
                    if s.last_toast.is_some_and(|t| t.elapsed() < SESSION_TOAST_EVERY) {
                        continue;
                    }
                    s.last_toast = Some(std::time::Instant::now());
                    let mut t = format!("{project}: +{} blocks this session", theme::format_count(s.placed));
                    if s.removed > 0 {
                        t.push_str(&format!(" (−{} broken)", theme::format_count(s.removed)));
                    }
                    (Level::Info, t)
                }
                tracker::Event::Finished(project) => (Level::Success, format!("{project} is finished!")),
            };
            self.notifications.push(level, text);
        }
    }

    /// Apply an action on projects to the database.
    fn project_action(&mut self, action: Action) {
        let Some(store) = &self.library.store else { return };
        let result = match action {
            Action::SaveProject(p) => store.save_project(&p),
            Action::AutoColor(id) => match store.project(&id) {
                Ok(Some(mut p)) => {
                    let png = crate::projects::read_png(&store.project_preview(&id));
                    p.color = png.map(|(rgba, _)| crate::projects::auto_color(&rgba)).or(p.color);
                    p.color_auto = true;
                    store.save_project(&p)
                }
                other => other.map(|_| ()),
            },
            Action::DeleteProject(id) => {
                self.tracker.reset(&id);
                store.delete_project(&id)
            }
            Action::Unlink(id) => {
                self.tracker.reset(&id);
                store.set_link(&id, None)
            }
            Action::SaveSession(s) => store.update_session(&s),
            Action::AddSession(id, s) => store.add_session(&id, &s).map(|_| ()),
            Action::HideSession(id, hidden) => store.set_session_hidden(id, hidden),
            Action::IgnoreDetected(key) => {
                self.tracker.take_detected(&key);
                store.dismiss(&key)
            }
            _ => Ok(()),
        };
        if let Err(e) = result {
            self.notifications.push(Level::Error, e.to_string());
        }
        self.library.refresh();
    }

    /// Use another data folder (`None`: the default one), copying the data
    /// there when it holds none yet.
    fn change_data_dir(&mut self, dir: Option<PathBuf>) {
        let target = dir.clone().unwrap_or_else(crate::library::default_dir);
        if self.library.root() == Some(target.as_path()) {
            self.settings.data_dir = dir;
            return;
        }
        if self.work_save.is_some() {
            return self.notifications.push(Level::Info, "Saving: try again in a moment");
        }
        let old = self.library.root().map(Path::to_owned);
        // Closing the database first writes everything into its file.
        self.library = Library::default();
        let db = litestudio_store::DB_FILE;
        if !target.join(db).exists()
            && let Some(old) = old.as_ref().filter(|o| o.join(db).exists())
        {
            if let Err(e) = crate::library::copy_data(old, &target) {
                self.notifications.push(Level::Error, format!("Couldn't copy your data to {}: {e}", target.display()));
                self.library = Library::open(old);
                return;
            }
            self.notifications.push(
                Level::Success,
                format!("Data copied to {} (the old folder {} is kept)", target.display(), old.display()),
            );
        }
        self.settings.data_dir = dir;
        self.library = Library::open(&target);
        if let Some(e) = self.library.error.clone() {
            self.notifications.push(Level::Error, e);
        }
        // The open work may not be in that folder: it will be saved as a new one.
        if let (Some(doc), Some(store)) = (&mut self.doc, &self.library.store)
            && let Some(w) = &doc.work
            && !matches!(store.work(&w.id), Ok(Some(_)))
        {
            doc.work = None;
        }
    }

    // ---------------------------------------------------------------- polling

    fn poll_jobs(&mut self, ctx: &egui::Context) {
        self.poll_updates();
        self.poll_projects(ctx);
        if let Some(result) = self.open_dialog.as_mut().and_then(Job::poll) {
            self.open_dialog = None;
            if let Ok(Some(path)) = result {
                self.request_open(ctx, OpenTarget::File(path));
            }
        }
        if let Some(result) = self.loading.as_mut().and_then(Job::poll) {
            self.loading = None;
            match result {
                Ok(doc) => self.on_loaded(ctx, doc),
                Err(e) => self.notifications.push(Level::Error, e),
            }
        }
        if let Some(result) = self.view_job.as_mut().and_then(|t| t.job.poll()) {
            let ViewTask { kind, doc: for_doc, .. } = self.view_job.take().expect("polled above");
            match (result, self.doc.as_mut().filter(|d| d.id == for_doc)) {
                (Ok((view, step)), Some(doc)) => {
                    match kind {
                        ViewJob::Commit(label, tool) => {
                            let step = step.expect("an edit computes its step");
                            self.library.log(
                                "edit",
                                serde_json::json!({
                                    "tool": tool,
                                    "label": label,
                                    "blocks_before": step.info.blocks_before,
                                    "blocks_after": step.info.blocks_after,
                                    "removed": step.info.removed(),
                                    "changed": step.info.changed(),
                                    "added": step.info.added(),
                                }),
                            );
                            doc.commit(step, view);
                            self.notifications.push(Level::Success, label);
                        }
                        ViewJob::Jump(steps) => doc.finish_jump(steps, view),
                        ViewJob::Preview(label, _) => doc.preview = Some(Preview { label, view }),
                        ViewJob::Rebake => {
                            doc.view = view;
                            doc.preview = None;
                        }
                    }
                    self.viewport.attach(ctx, &self.gpu, doc.shown(), false);
                }
                (Err(e), _) => self.notifications.push(Level::Error, e),
                _ => {}
            }
        }
        if let Some(result) = self.export_dialog.as_mut().and_then(Job::poll) {
            self.export_dialog = None;
            let start = std::mem::take(&mut self.export_starts_project);
            if let Ok(Some(path)) = result {
                self.export(ctx, path, start);
            }
        }
        if let Some(result) = self.export_write.as_mut().and_then(|t| t.job.poll()) {
            let ExportTask { doc: for_doc, structure, project, .. } = self.export_write.take().expect("polled above");
            match result {
                Ok(path) => {
                    // What was written is the file's content now (still dirty if
                    // the document changed meanwhile).
                    if let Some(doc) = self.doc.as_mut().filter(|d| d.id == for_doc) {
                        doc.mark_saved(path.clone(), structure);
                    }
                    self.settings.push_recent(path.clone());
                    self.library.log(
                        "export",
                        serde_json::json!({"file": path.display().to_string(), "blocks": structure_blocks(&self.doc)}),
                    );
                    self.notifications.push(Level::Success, format!("Exported: {}", path.display()));
                    if project.is_some() {
                        self.start_project(ctx, project, Some(path), None);
                    }
                    self.after_save(ctx);
                }
                Err(e) => self.notifications.push(Level::Error, e),
            }
        }
        if let Some(result) = self.work_save.as_mut().and_then(|t| t.job.poll()) {
            let SaveTask { doc: for_doc, link, structure, .. } = self.work_save.take().expect("polled above");
            let doc = self.doc.as_mut().filter(|d| d.id == for_doc);
            match (result, doc, &mut self.library.store) {
                (Ok(items), Some(doc), Some(store)) => {
                    let (work, steps) = doc.work_rows(&link, &items);
                    match store.save_work(&work, &steps) {
                        Ok(()) => {
                            let first = doc.work.is_none();
                            doc.mark_work_saved(link, structure);
                            self.library.log(
                                "save_work",
                                serde_json::json!({"work": work.id, "steps": steps.len(), "head": work.head, "first": first}),
                            );
                            self.library.refresh();
                            self.notifications.push(Level::Success, format!("Saved: {}", work.name));
                            self.after_save(ctx);
                        }
                        Err(e) => self.notifications.push(Level::Error, format!("Couldn't save the work: {e}")),
                    }
                }
                (Err(e), ..) => self.notifications.push(Level::Error, e),
                _ => {}
            }
        }
        for event in self.resources.poll(ctx, !self.settings.flat_colours) {
            match event {
                resources::Event::Loaded => {
                    self.settings.resource_sources = self.resources.sources.clone();
                    self.notifications.push(Level::Success, format!("Textures: {}", self.resources.describe()));
                }
                resources::Event::Downloaded(jar) => {
                    self.notifications.push(Level::Success, format!("Minecraft downloaded: {}", jar.display()));
                }
                resources::Event::Failed(e) => self.notifications.push(Level::Error, e),
            }
        }
        // Re-bake the document when textures appeared, changed or were turned off.
        let (_, wanted) = self.bake_source();
        if let Some(doc) = &self.doc
            && self.view_job.is_none()
            && self.loading.is_none()
            && doc.view.resources != wanted
        {
            let structure = doc.structure().clone();
            self.start_view_job(ctx, ViewJob::Rebake, structure);
        }
    }

    /// The question that asked for a save or an export can go on.
    fn after_save(&mut self, ctx: &egui::Context) {
        match self.confirm.take() {
            Some(Confirm::Quit) if !self.has_unsaved_changes() => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Some(Confirm::Open(next)) if !self.has_unsaved_changes() => self.open_target(ctx, next),
            other => self.confirm = other,
        }
    }

    fn on_loaded(&mut self, ctx: &egui::Context, mut doc: Document) {
        if let Some(shown) = self.loading_project.take() {
            doc.path = shown;
        } else if doc.work.is_none() {
            self.settings.push_recent(doc.path.clone());
        }
        self.library.log(
            "open",
            serde_json::json!({
                "file": doc.path.display().to_string(),
                "work": doc.work.as_ref().map(|w| w.id.clone()),
                "blocks": doc.structure().block_count(),
                "load_ms": doc.load_time.as_millis() as u64,
            }),
        );
        // Whatever was being built belonged to the previous document.
        self.view_job = None;
        self.viewport.picking = false;
        self.locator = None;
        self.viewport.set_highlight(None);
        self.filters = ViewFilters::default();
        self.viewport.attach(ctx, &self.gpu, doc.shown(), true);
        self.split.reset();
        self.replace = ReplacePage::default();
        self.prune = PruneTool::default();
        self.progress = ProgressTool::default();
        self.inspect = InspectTool::default();
        self.notifications.push(
            Level::Success,
            format!(
                "{}: {} blocks loaded in {:.0?}",
                doc.file_name(),
                theme::format_count(doc.structure().block_count() as u64),
                doc.load_time
            ),
        );
        if let Some(b) = doc.view.world.bounds() {
            self.layer_value = b.max.y - 1;
        }
        self.doc = Some(doc);
        if self.page.standalone() {
            self.page = Page::Inspect;
        }
        if let Some(id) = self.loading_remaining.take()
            && let Some((_, link)) = self.library.links.iter().find(|(p, _)| *p == id)
            && let Some(doc) = &self.doc
        {
            self.progress.follow(ctx, link, doc.path.clone());
            self.page = Page::Progress;
        }
    }

    fn apply(&mut self, ctx: &egui::Context, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::OpenDialog => {
                    if self.open_dialog.is_none() {
                        self.open_dialog = Some(dialogs::open_schematic(ctx));
                    }
                }
                Action::Open(path) => self.request_open(ctx, OpenTarget::File(path)),
                Action::OpenWork(id) => self.request_open(ctx, OpenTarget::Work(id)),
                Action::SaveWork => self.save_work(ctx),
                Action::DeleteWork(id) => {
                    if self.doc.as_ref().and_then(|d| d.work.as_ref()).is_some_and(|w| w.id == id) {
                        self.notifications.push(Level::Info, "This work is open: close it first");
                    } else if let Some(store) = &mut self.library.store {
                        match store.delete_work(&id) {
                            Ok(()) => self.notifications.push(Level::Success, "Work deleted"),
                            Err(e) => self.notifications.push(Level::Error, e.to_string()),
                        }
                        self.library.refresh();
                    }
                }
                Action::LogEvent(kind, data) => self.library.log(kind, data),
                Action::ExportAndStartProject => {
                    self.export_starts_project = true;
                    self.apply(ctx, vec![Action::ExportDialog]);
                    if self.export_dialog.is_none() {
                        self.export_starts_project = false;
                    }
                }
                Action::NewProjectFromDoc => self.start_project(ctx, None, None, None),
                Action::TrackDetected(key) => self.track_detected(ctx, &key),
                Action::ReadNow(id) => self.tracker.read_now(&id),
                Action::OpenProject(id) => self.request_open(ctx, OpenTarget::Project(id, false)),
                Action::ShowRemaining(id) => self.request_open(ctx, OpenTarget::Project(id, true)),
                Action::FollowAsProject(link) => self.start_project(ctx, None, None, Some(*link)),
                Action::ShowProject(id) => {
                    self.projects_page.select(&id);
                    self.page = Page::Projects;
                }
                a @ (Action::SaveProject(_)
                | Action::AutoColor(_)
                | Action::DeleteProject(_)
                | Action::Unlink(_)
                | Action::SaveSession(_)
                | Action::AddSession(..)
                | Action::HideSession(..)
                | Action::IgnoreDetected(_)) => self.project_action(a),
                Action::ForgetRecent(path) => self.settings.forget_recent(&path),
                Action::Navigate(page) => {
                    self.page = page;
                    self.viewport.picking = false;
                }
                Action::Notify(level, text) => self.notifications.push(level, text),
                Action::Edit { label, kind, structure } => {
                    self.start_view_job(ctx, ViewJob::Commit(label, kind), structure);
                }
                Action::Undo | Action::Redo | Action::Jump(_) => {
                    let steps = match action {
                        Action::Undo => -1,
                        Action::Redo => 1,
                        Action::Jump(n) => n,
                        _ => unreachable!(),
                    };
                    if steps != 0
                        && self.view_job.is_none()
                        && let Some(s) = self.doc.as_ref().and_then(|d| d.jump_target(steps))
                    {
                        self.start_view_job(ctx, ViewJob::Jump(steps), s);
                    }
                }
                Action::Preview(Some((label, structure))) => {
                    self.start_view_job(ctx, ViewJob::Preview(label, None), structure);
                }
                Action::PreviewTinted { label, structure, tint_from, color } => {
                    self.start_view_job(ctx, ViewJob::Preview(label, Some((tint_from, color))), structure);
                }
                Action::Preview(None) => {
                    self.drop_pending_preview();
                    if let Some(doc) = &mut self.doc
                        && doc.preview.take().is_some()
                    {
                        self.viewport.attach(ctx, &self.gpu, doc.shown(), false);
                    }
                }
                Action::ExportDialog => {
                    if let Some(doc) = &self.doc
                        && self.export_dialog.is_none()
                        && self.export_write.is_none()
                    {
                        let stem = doc.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                        let name = if doc.is_dirty() {
                            format!("{stem}_edited.litematic")
                        } else {
                            format!("{stem}.litematic")
                        };
                        self.export_dialog = Some(dialogs::save_schematic(ctx, name));
                    }
                }
                Action::OpenSettings(section) => self.open_settings(section),
                Action::Locate(request) => {
                    self.drop_pending_preview();
                    if let Some(doc) = &mut self.doc {
                        if doc.preview.take().is_some() {
                            self.viewport.attach(ctx, &self.gpu, doc.shown(), false);
                        }
                        // The blocks must be seen wherever they are: drop the view
                        // filters (shown regions, isolated blocks, layer).
                        if self.filters != ViewFilters::default() {
                            self.filters = ViewFilters::default();
                            self.notifications
                                .push(Level::Info, "View filters removed to show all the blocks searched for");
                        }
                        let structure = doc.structure().clone();
                        self.locator = Some(Locator::new(ctx, request, structure, doc.revision));
                        self.page = Page::Inspect;
                    }
                }
            }
        }
    }

    /// A preview still being built would show up after it was closed.
    fn drop_pending_preview(&mut self) {
        if self.view_job.as_ref().is_some_and(|t| matches!(t.kind, ViewJob::Preview(..))) {
            self.view_job = None;
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        // A world folder dropped on the progress page: follow the build in it.
        if self.page == Page::Progress
            && self.doc.is_some()
            && let Some(world) = dropped.iter().find(|p| litestudio_world::is_world_dir(p))
        {
            self.progress.load_capture(ctx, world.clone());
            return;
        }
        if let Some(path) = dropped.into_iter().find(|p| is_litematic(p)) {
            // On the progress page, a dropped file is the survival capture.
            if self.page == Page::Progress && self.doc.is_some() {
                self.progress.load_capture(ctx, path);
            } else {
                self.request_open(ctx, OpenTarget::File(path));
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let cmd = |k| KeyboardShortcut::new(Modifiers::COMMAND, k);
        let cmd_shift = |k| KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, k);
        // In a text field, Ctrl+Z / Ctrl+Y undo the text, not the document.
        let typing = ctx.egui_wants_keyboard_input();
        let has_doc = self.doc.is_some();
        let mut search = false;
        ctx.input_mut(|i| {
            if i.consume_shortcut(&cmd(Key::O)) {
                actions.push(Action::OpenDialog);
            }
            if i.consume_shortcut(&cmd(Key::S)) {
                actions.push(Action::SaveWork);
            }
            if i.consume_shortcut(&cmd(Key::E)) {
                actions.push(Action::ExportDialog);
            }
            if !typing && (i.consume_shortcut(&cmd_shift(Key::Z)) || i.consume_shortcut(&cmd(Key::Y))) {
                actions.push(Action::Redo);
            }
            if !typing && i.consume_shortcut(&cmd(Key::Z)) {
                actions.push(Action::Undo);
            }
            if i.consume_shortcut(&cmd(Key::Comma)) {
                actions.push(Action::OpenSettings(None));
            }
            if i.consume_key(Modifiers::NONE, Key::F1) {
                self.show_help = !self.show_help;
            }
            if i.consume_shortcut(&cmd(Key::F)) {
                search = true;
            }
            // Ctrl+1…7: the pages, in the rail's order.
            let keys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7];
            for (key, page) in keys.into_iter().zip(Page::ALL) {
                if i.consume_shortcut(&cmd(key)) && (page.standalone() || has_doc) {
                    actions.push(Action::Navigate(page));
                }
            }
        });
        if search {
            ctx.memory_mut(|m| m.request_focus(crate::pages::search_id()));
        }
        if ctx.egui_wants_keyboard_input()
            || self.doc.is_none()
            || matches!(self.page, Page::Home | Page::Projects | Page::Replace)
        {
            return;
        }
        let isolate = ctx.input(|i| i.key_pressed(Key::I) && !i.modifiers.command);
        if isolate && let Some(h) = self.viewport.hover {
            self.toggle_hovered_type(h.state);
        }
        let (frame, up, down, presets) = ctx.input(|i| {
            (
                i.key_pressed(Key::F) && !i.modifiers.command,
                i.key_pressed(Key::PageUp),
                i.key_pressed(Key::PageDown),
                [Key::Num1, Key::Num2, Key::Num3, Key::Num4].map(|k| i.key_pressed(k)),
            )
        });
        if frame {
            self.viewport.frame_all();
        }
        for (pressed, preset) in
            presets.into_iter().zip([ViewPreset::Iso, ViewPreset::Top, ViewPreset::Front, ViewPreset::Side])
        {
            if pressed {
                self.viewport.preset(preset);
            }
        }
        if (up || down)
            && let Some(b) = self.doc.as_ref().and_then(|d| d.shown().world.bounds())
        {
            if self.filters.layer.is_none() {
                self.layer_value = b.max.y - 1;
            }
            self.layer_value = (self.layer_value + i32::from(up) - i32::from(down)).clamp(b.min.y, b.max.y - 1);
            self.filters.layer = Some(self.layer_value);
        }
    }

    /// Add the type of the block `state` (of the shown view) to the visible
    /// blocks, or remove it.
    fn toggle_hovered_type(&mut self, state: u32) {
        let Some(doc) = &self.doc else { return };
        let palette = &doc.shown().structure.palette;
        let Some(block) = palette.get(state as usize) else { return };
        let id = block.id().to_owned();
        let shown = self.filters.toggle_block_type(&id);
        let name = crate::pages::short_id(&id);
        let text = if shown { format!("Filter: {name} added") } else { format!("Filter: {name} removed") };
        self.notifications.push(Level::Info, text);
    }

    // ---------------------------------------------------------------- layout

    /// Go to the settings page (at `section`), remembering where to come back.
    fn open_settings(&mut self, section: Option<SettingsSection>) {
        if self.page != Page::Settings {
            self.before_settings = self.page;
            self.page = Page::Settings;
            self.viewport.picking = false;
        }
        if let Some(s) = section {
            self.settings_page.section = s;
        }
    }

    fn close_settings(&mut self) {
        let back = self.before_settings;
        self.page = if back.standalone() || self.doc.is_some() { back } else { Page::Home };
    }

    /// The rail: home, then the tools for the open schematic in the order of
    /// the workflow; at the bottom, what is about the whole app (projects,
    /// settings).
    fn nav_rail(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let has_doc = self.doc.is_some();
        let mut page_button = |ui: &mut egui::Ui, page: Page, hint: &str| {
            let enabled = page.standalone() || has_doc;
            let selected = self.page == page && enabled;
            let r = ui
                .add_enabled_ui(enabled, |ui| nav_button(ui, page.icon(), selected))
                .inner
                .on_hover_text(format!("{}{hint}", page.title()))
                .on_disabled_hover_text(format!("{}: open a schematic first", page.title()));
            if r.clicked() {
                if page == Page::Settings {
                    actions.push(Action::OpenSettings(None));
                } else {
                    actions.push(Action::Navigate(page));
                }
            }
            ui.add_space(4.0);
        };
        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            ui.add(egui::Image::new(&self.resources.logo).fit_to_exact_size(Vec2::splat(36.0)))
                .on_hover_text(crate::branding::NAME);
            ui.add_space(14.0);
            page_button(ui, Page::Home, " (Ctrl+1)");
            rail_separator(ui);
            for (i, page) in Page::TOOLS.into_iter().enumerate() {
                page_button(ui, page, &format!(" (Ctrl+{})", i + 2));
            }
        });
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            ui.add_space(10.0);
            page_button(ui, Page::Settings, " (Ctrl+,)");
            page_button(ui, Page::Projects, " (Ctrl+7)");
            rail_separator(ui);
        });
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.horizontal_centered(|ui| {
            ui.add_space(4.0);
            match &self.doc {
                Some(doc) => {
                    ui.label(RichText::new(doc.title()).strong().size(15.0))
                        .on_hover_text(doc.path.display().to_string());
                    // Where the content stands: saved, or not.
                    if doc.is_dirty() {
                        let text = RichText::new(format!("{}  Unsaved changes", icons::WARNING_CIRCLE))
                            .color(color::WARNING)
                            .size(13.0);
                        if ui
                            .add(egui::Button::new(text).frame(false))
                            .on_hover_text("Save your work with its whole history (Ctrl+S)")
                            .clicked()
                        {
                            actions.push(Action::SaveWork);
                        }
                    } else if let Some(w) = &doc.work {
                        ui.label(
                            RichText::new(format!("{}  Saved {}", icons::CHECK, crate::timefmt::ago(w.saved_at)))
                                .color(color::TEXT_DIM)
                                .size(13.0),
                        )
                        .on_hover_text(format!("“{}” in the data folder, with its whole history", w.name));
                    } else {
                        ui.label(RichText::new(doc.file_name()).color(color::TEXT_FAINT).size(13.0));
                    }
                    // What the edits changed since the file was opened.
                    let delta = doc.structure().block_count() as i64 - doc.opened_blocks as i64;
                    if delta != 0 {
                        let sign = if delta < 0 { "−" } else { "+" };
                        theme::badge(
                            ui,
                            format!("{sign}{} blocks", theme::format_count(delta.unsigned_abs())),
                            if delta < 0 { color::ACCENT } else { color::WARNING },
                        )
                        .on_hover_text(format!(
                            "Since opening: {} to {} blocks",
                            theme::format_count(doc.opened_blocks as u64),
                            theme::format_count(doc.structure().block_count() as u64)
                        ));
                    }
                    if let Some(p) = &doc.preview {
                        theme::chip(ui, icons::EYE, &format!("Preview: {}", p.label), false);
                    }
                }
                None => {
                    ui.label(RichText::new(crate::branding::NAME).strong().size(15.0));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(r) = &self.updater.available {
                    let text =
                        RichText::new(format!("{}  Version {}", icons::DOWNLOAD_SIMPLE, r.version)).color(color::BG);
                    if ui
                        .add(egui::Button::new(text).fill(color::ACCENT))
                        .on_hover_text("A new version of Survivatica is available")
                        .clicked()
                    {
                        self.updater.window = true;
                    }
                }
                if ui
                    .button(format!("{}  Open", icons::FOLDER_OPEN))
                    .on_hover_text("Open a .litematic (Ctrl+O)")
                    .clicked()
                {
                    actions.push(Action::OpenDialog);
                }
                let doc = self.doc.as_ref();
                ui.add_enabled_ui(doc.is_some() && self.export_write.is_none(), |ui| {
                    ui.menu_button(format!("{}  Export", icons::EXPORT), |ui| {
                        if ui
                            .add(egui::Button::new(format!("{}  Export…", icons::EXPORT)).shortcut_text("Ctrl+E"))
                            .on_hover_text("Write the schematic (with your changes) to a .litematic for Litematica")
                            .clicked()
                        {
                            actions.push(Action::ExportDialog);
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                self.library.store.is_some(),
                                egui::Button::new(format!("{}  Export and start a project…", icons::KANBAN)),
                            )
                            .on_hover_text(
                                "Export, then follow the build in survival: once placed with Litematica in a \
                                 singleplayer world, it is linked to it automatically",
                            )
                            .clicked()
                        {
                            actions.push(Action::ExportAndStartProject);
                            ui.close();
                        }
                    })
                    .response
                    .on_hover_text("Write the schematic to a .litematic (Ctrl+E)");
                });
                ui.add_enabled_ui(doc.is_some() && self.work_save.is_none() && self.library.store.is_some(), |ui| {
                    if ui
                        .button(format!("{}  Save", icons::FLOPPY_DISK))
                        .on_hover_text(
                            "Save your work and its whole history in the data folder, to reopen it later (Ctrl+S)",
                        )
                        .clicked()
                    {
                        actions.push(Action::SaveWork);
                    }
                });
                ui.separator();
                let busy = self.view_job.is_some();
                let redo = doc.and_then(Document::redo_label);
                ui.add_enabled_ui(redo.is_some() && !busy, |ui| {
                    let tip = redo.map_or("Nothing to redo".to_owned(), |l| format!("Redo: {l} (Ctrl+Shift+Z)"));
                    if theme::tool_button(ui, icons::ARROW_U_UP_RIGHT, false, &tip).clicked() {
                        actions.push(Action::Redo);
                    }
                });
                let undo = doc.and_then(Document::undo_label);
                ui.add_enabled_ui(undo.is_some() && !busy, |ui| {
                    let tip = undo.map_or("Nothing to undo".to_owned(), |l| format!("Undo: {l} (Ctrl+Z)"));
                    if theme::tool_button(ui, icons::ARROW_U_UP_LEFT, false, &tip).clicked() {
                        actions.push(Action::Undo);
                    }
                });
                if let Some(doc) = doc {
                    history_menu(ui, doc, !busy, actions);
                }
                ui.add_space(8.0);
                // Background work, most important first.
                let task = self
                    .loading
                    .as_ref()
                    .map(|j| (j.label.clone(), j.progress()))
                    .or_else(|| self.view_job.as_ref().map(|t| (t.job.label.clone(), -1.0)))
                    .or_else(|| self.work_save.as_ref().map(|t| (t.job.label.clone(), -1.0)))
                    .or_else(|| self.split.progress().map(|p| ("Splitting".to_owned(), p)))
                    .or_else(|| self.resources.busy_label().map(|(l, p)| (l.to_owned(), p)))
                    .or_else(|| self.viewport.streaming_progress().map(|p| ("Building meshes".to_owned(), p)));
                if let Some((label, p)) = task {
                    if p >= 0.0 {
                        ui.add(egui::ProgressBar::new(p).desired_width(120.0).show_percentage());
                    } else {
                        ui.spinner();
                    }
                    ui.label(RichText::new(label).color(color::TEXT_DIM));
                }
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            match (&self.doc, self.viewport.hover) {
                (Some(doc), Some(h)) if !self.page.standalone() => {
                    let view = doc.shown();
                    let state = view.structure.palette[h.state as usize].clone();
                    let color = view.palette.baked.get(h.state).color;
                    let icon = self.resources.icons.get(&IconKey::Block(state.clone()));
                    theme::block_icon(ui, icon.as_ref(), color, 18.0);
                    ui.label(RichText::new(state.name()).monospace().size(12.5));
                    ui.label(
                        RichText::new(format!("{}  {}  {}", h.pos.x, h.pos.y, h.pos.z))
                            .color(color::TEXT_DIM)
                            .size(12.5),
                    );
                }
                (Some(_), _) => {
                    ui.label(RichText::new("Hover a block to identify it").color(color::TEXT_FAINT).size(12.5));
                }
                _ => {}
            }
            ui.separator();
            // Active filters, removable.
            if let Some(y) = self.filters.layer
                && theme::chip(ui, icons::STACK, &format!("Layers ≤ Y {y}"), true)
            {
                self.filters.layer = None;
            }
            let mut remove_region = None;
            for (i, (label, _)) in self.filters.regions.iter().enumerate() {
                if theme::chip(ui, icons::SELECTION_ALL, label, true) {
                    remove_region = Some(i);
                }
            }
            if let Some(i) = remove_region {
                self.filters.regions.remove(i);
            }
            let mut remove_block = None;
            for (i, (label, _)) in self.filters.blocks.iter().enumerate() {
                if theme::chip(ui, icons::FUNNEL, label, true) {
                    remove_block = Some(i);
                }
            }
            if let Some(i) = remove_block {
                self.filters.blocks.remove(i);
            }
            if self.filters.regions.len() + self.filters.blocks.len() > 1
                && ui.small_button("Clear all").on_hover_text("Remove all block and region filters").clicked()
            {
                self.filters.regions.clear();
                self.filters.blocks.clear();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.doc.is_some() {
                    ui.label(
                        RichText::new(format!("{:.0} fps", self.viewport.fps())).color(color::TEXT_FAINT).size(12.0),
                    );
                }
                let (glyph, c) = match self.resources.status {
                    resources::Status::Ready if !self.settings.flat_colours => (icons::IMAGES, color::ACCENT),
                    resources::Status::Failed(_) => (icons::WARNING, color::ERROR),
                    _ => (icons::PALETTE, color::TEXT_FAINT),
                };
                let text =
                    if self.settings.flat_colours { "Flat colors".to_owned() } else { self.resources.describe() };
                let r = ui
                    .add(egui::Button::new(RichText::new(format!("{glyph}  {text}")).color(c).size(12.0)).frame(false));
                if r.on_hover_text("Minecraft textures: click for settings").clicked() {
                    self.open_settings(Some(SettingsSection::Textures));
                }
            });
        });
    }

    /// Floating toolbar over the viewport: navigation mode, viewpoints, layers.
    fn viewport_toolbar(&mut self, ui: &mut egui::Ui, rect: egui::Rect, bounds: Option<BlockBox>) {
        let area = egui::Rect::from_min_size(rect.min + Vec2::splat(12.0), Vec2::new(rect.width() - 24.0, 40.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            egui::Frame::new()
                .fill(color::CARD.gamma_multiply(0.94))
                .stroke(egui::Stroke::new(1.0, color::BORDER))
                .corner_radius(10)
                .inner_margin(egui::Margin::symmetric(6, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let mode = self.viewport.controller.mode;
                        let orbit = "Orbit (V): left click to rotate, right click to pan, wheel to zoom";
                        if theme::tool_button(ui, icons::GLOBE_HEMISPHERE_WEST, mode == NavMode::Orbit, orbit).clicked()
                        {
                            self.viewport.controller.set_mode(NavMode::Orbit);
                        }
                        let fly =
                            "Fly (V): WASD or ZQSD, Space / Shift to go up and down, drag to look, Ctrl to speed up";
                        if theme::tool_button(ui, icons::AIRPLANE_TILT, mode == NavMode::Fly, fly).clicked() {
                            self.viewport.controller.set_mode(NavMode::Fly);
                        }
                        ui.separator();
                        if theme::tool_button(ui, icons::CROSSHAIR, false, "Frame (F)").clicked() {
                            self.viewport.frame_all();
                        }
                        ui.menu_button(theme::icon(icons::CAMERA, 17.0), |ui| {
                            for (label, key, preset) in [
                                ("Isometric", "1", ViewPreset::Iso),
                                ("Top", "2", ViewPreset::Top),
                                ("Front", "3", ViewPreset::Front),
                                ("Side", "4", ViewPreset::Side),
                            ] {
                                if ui.add(egui::Button::new(label).shortcut_text(key)).clicked() {
                                    self.viewport.preset(preset);
                                    ui.close();
                                }
                            }
                        })
                        .response
                        .on_hover_text("Viewpoints");
                        ui.separator();
                        let layered = self.filters.layer.is_some();
                        if theme::tool_button(ui, icons::STACK, layered, "Layer view (Page Up / Page Down)").clicked() {
                            if layered {
                                self.filters.layer = None;
                            } else if let Some(b) = bounds {
                                self.layer_value = self.layer_value.clamp(b.min.y, b.max.y - 1);
                                self.filters.layer = Some(self.layer_value);
                            }
                        }
                        if layered && let Some(b) = bounds {
                            let slider = egui::Slider::new(&mut self.layer_value, b.min.y..=b.max.y - 1)
                                .text("Y")
                                .clamping(egui::SliderClamping::Always);
                            if ui.add(slider).changed() {
                                self.filters.layer = Some(self.layer_value);
                            }
                        }
                    });
                });
        });
    }

    fn help_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_help;
        let mut all = false;
        egui::Window::new("Keyboard shortcuts").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            egui::Grid::new("shortcuts").num_columns(2).spacing(Vec2::new(24.0, 6.0)).striped(true).show(ui, |ui| {
                for (group, keys) in crate::pages::SHORTCUTS {
                    ui.label(RichText::new(*group).strong().color(color::TEXT_DIM));
                    ui.end_row();
                    for (key, what) in *keys {
                        ui.label(RichText::new(*key).monospace().color(color::ACCENT));
                        ui.label(*what);
                        ui.end_row();
                    }
                }
            });
            ui.add_space(6.0);
            all = ui.link("All shortcuts in the settings").clicked();
        });
        self.show_help = open && !all;
        if all {
            self.open_settings(Some(SettingsSection::Shortcuts));
        }
    }

    fn confirm_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let Some(confirm) = &self.confirm else { return };
        let quitting = matches!(confirm, Confirm::Quit);
        let (mut discard, mut cancel, mut export, mut save) = (false, false, false, false);
        let can_save = self.library.store.is_some();
        egui::Modal::new(egui::Id::unique("confirm-unsaved")).show(ctx, |ui| {
            ui.set_max_width(480.0);
            ui.horizontal(|ui| {
                ui.label(theme::icon(icons::WARNING, 22.0).color(color::WARNING));
                ui.heading("Unsaved changes");
            });
            ui.label("Save your work to reopen it later with its whole history, or export it as a .litematic.");
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if can_save {
                    save = theme::primary_button(ui, format!("{}  Save", icons::FLOPPY_DISK)).clicked();
                }
                export = ui.button(format!("{}  Export…", icons::EXPORT)).clicked();
                discard = ui.button(if quitting { "Quit without saving" } else { "Discard changes" }).clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if save || export {
            // The question stays until the work is saved or the file written:
            // then the app quits or opens the other one.
            actions.push(if save { Action::SaveWork } else { Action::ExportDialog });
        } else if discard {
            match self.confirm.take() {
                Some(Confirm::Open(target)) => self.open_target(ctx, target),
                Some(Confirm::Quit) => {
                    self.allow_close = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                None => {}
            }
        } else if cancel {
            self.confirm = None;
        }
    }
}

impl eframe::App for LitestudioApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.has_unsaved_changes() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm = Some(Confirm::Quit);
        }
        self.poll_jobs(&ctx);
        self.handle_dropped_files(&ctx);
        let mut actions = Vec::new();
        self.shortcuts(&ctx, &mut actions);

        egui::Panel::left("nav")
            .exact_size(64.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(color::BG).stroke(egui::Stroke::new(1.0, color::BORDER)))
            .show(ui, |ui| self.nav_rail(ui, &mut actions));
        egui::Panel::top("top")
            .exact_size(46.0)
            .frame(egui::Frame::new().fill(color::PANEL).inner_margin(egui::Margin::symmetric(12, 0)))
            .show(ui, |ui| self.top_bar(ui, &mut actions));
        egui::Panel::bottom("status")
            .exact_size(28.0)
            .frame(egui::Frame::new().fill(color::BG).inner_margin(egui::Margin::symmetric(12, 0)))
            .show(ui, |ui| self.status_bar(ui));

        let workspace = self.doc.is_some() && !self.page.standalone();
        let busy = self.loading.is_some() || self.view_job.is_some();
        let page = self.page;
        let mut cx = PageContext {
            ctx: ctx.clone(),
            doc: self.doc.as_ref(),
            busy,
            viewport: &mut self.viewport,
            filters: &mut self.filters,
            gpu: &self.gpu,
            settings: &mut self.settings,
            resources: &mut self.resources,
            library: &self.library,
            tracker: &self.tracker,
            thumbnails: &mut self.thumbnails,
            actions: &mut actions,
        };
        // Replace is a full page; the other tools sit beside the 3D view.
        let full_page = workspace && page == Page::Replace;
        if workspace && !full_page {
            egui::Panel::right("tool")
                .resizable(true)
                .default_size(380.0)
                .size_range(320.0..=620.0)
                .frame(egui::Frame::new().fill(color::PANEL).inner_margin(egui::Margin::same(14)))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::icon(page.icon(), 22.0).color(color::ACCENT));
                        ui.heading(page.title());
                    });
                    ui.add_space(6.0);
                    match page {
                        Page::Inspect => self.inspect.panel(ui, &mut cx),
                        Page::Split => self.split.panel(ui, &mut cx),
                        Page::Progress => self.progress.panel(ui, &mut cx),
                        Page::Prune => self.prune.panel(ui, &mut cx),
                        Page::Home | Page::Projects | Page::Settings | Page::Replace => {}
                    }
                });
            // Region boxes on the split tool (or while showing only a selection),
            // wrong blocks while previewing the progress result, interior zones
            // on the clean-up tool.
            let mut overlays = self.split.tick(&mut cx, page == Page::Split);
            self.progress.tick(&mut cx);
            overlays.extend(self.progress.overlays(&cx));
            if page == Page::Prune {
                overlays.extend(self.prune.overlays(&cx));
            }
            cx.viewport.set_overlays(overlays);
        }
        let mut toolbar = None;
        let mut leave_settings = false;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(color::BG)).show(ui, |ui| {
            if page == Page::Settings {
                leave_settings = !self.settings_page.show(ui, cx.settings, cx.resources, cx.library);
                return;
            }
            if page == Page::Projects {
                self.projects_page.show(ui, &mut cx);
                return;
            }
            if !workspace {
                home::show(ui, &mut cx);
                return;
            }
            if full_page {
                self.replace.page(ui, &mut cx);
                return;
            }
            let Some(doc) = cx.doc else { return };
            let view = doc.shown();
            let diagonal = view.world.bounds().map_or(64.0, |b| b.size().as_vec3().length());
            cx.viewport.settings.fog_density =
                if cx.settings.fog { litestudio_render::RenderSettings::fog_for_size(diagonal) } else { 0.0 };
            cx.viewport.set_filter(&ctx, view, cx.filters.to_filter(&view.structure.palette));
            let response = cx.viewport.show(ui, cx.gpu, view);
            toolbar = Some((response.rect, view.world.bounds(), doc.preview.as_ref().map(|p| p.label.clone())));
        });
        let viewport_rect = toolbar.as_ref().map(|t| t.0);
        if let Some(h) = self.viewport.middle_clicked.take() {
            self.toggle_hovered_type(h.state);
        }
        if let Some((rect, bounds, preview)) = toolbar {
            egui::Area::new(egui::Id::unique("viewport-toolbar"))
                .fixed_pos(rect.min)
                .order(egui::Order::Middle)
                .show(&ctx, |ui| self.viewport_toolbar(ui, rect, bounds));
            if let Some(label) = preview
                && self.locator.is_none()
            {
                preview_banner(&ctx, rect, &label, &mut actions);
            }
        }
        // Block locator: zones, camera, highlight, before / after.
        if let (Some(loc), Some(doc)) = (&mut self.locator, &self.doc) {
            let mut keep = !loc.is_stale(doc.revision);
            if keep {
                loc.update(&ctx, &mut self.viewport);
                if let Some(rect) = viewport_rect {
                    keep = loc.show(&ctx, rect, &mut self.viewport, doc.structure(), &mut actions);
                }
            }
            if !keep {
                self.viewport.set_highlight(None);
                self.locator = None;
            }
        }

        if leave_settings {
            self.close_settings();
        }
        self.settings_page.poll(&mut self.settings, &self.resources);
        if let Some(dir) = self.settings_page.take_data_request() {
            self.change_data_dir(dir);
        }
        if self.settings_page.take_changed() {
            self.apply_view_settings();
            ctx.set_zoom_factor(self.settings.ui_scale);
        }
        if self.settings_page.take_resources_changed() {
            if self.settings.flat_colours {
                self.resources.use_flat_colours();
            } else if !self.settings.resource_sources.is_empty() {
                self.resources.load(&ctx, self.settings.resource_sources.clone());
            }
        }
        self.help_window(&ctx);
        if self.settings_page.take_check_updates() {
            self.check_updates(&ctx, true);
        }
        self.update_window(&ctx);
        self.confirm_window(&ctx, &mut actions);
        self.apply(&ctx, actions);
        self.notifications.show(&ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, Settings::KEY, &self.settings);
    }
}

/// Button listing what was done to the document, oldest first, with the
/// undone steps that Ctrl+Y would bring back.
fn history_menu(ui: &mut egui::Ui, doc: &Document, enabled: bool, actions: &mut Vec<Action>) {
    let done: Vec<&str> = doc.history().collect();
    let undone: Vec<&str> = doc.redo_history().collect();
    let tip = format!("History: {} change{}", done.len(), if done.len() > 1 { "s" } else { "" });
    ui.menu_button(theme::icon(icons::CLOCK_COUNTER_CLOCKWISE, 17.0), |ui| {
        ui.set_min_width(340.0);
        ui.label(RichText::new("History").strong());
        ui.label(RichText::new("Click a line to go back to that state.").size(11.5).color(color::TEXT_FAINT));
        ui.add_space(4.0);
        // One line per state; `steps` from the current one (0: current).
        let mut row = |ui: &mut egui::Ui, glyph: &str, text: &str, tone: egui::Color32, steps: isize| {
            let current = steps == 0;
            let text = RichText::new(text).size(13.0).color(tone);
            let label = format!("{glyph}  ");
            let b = egui::Button::new(
                RichText::new(label).color(tone).family(egui::FontFamily::Name(theme::ICON_FAMILY.into())),
            )
            .right_text(if current { text.strong() } else { text })
            .frame(current)
            .min_size(egui::vec2(ui.available_width(), 22.0));
            if ui.add_enabled(enabled && !current, b).clicked() {
                actions.push(Action::Jump(steps));
                ui.close();
            }
        };
        let n = done.len() as isize;
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            row(ui, icons::FOLDER_OPEN, &format!("Opened {}", doc.file_name()), color::TEXT_DIM, -n);
            for (i, label) in done.iter().enumerate() {
                row(ui, icons::CHECK, label, color::TEXT, i as isize + 1 - n);
            }
            if !undone.is_empty() {
                ui.separator();
                ui.label(RichText::new("Undone (Ctrl+Y to redo)").size(11.5).color(color::TEXT_FAINT));
                for (j, label) in undone.iter().enumerate() {
                    row(ui, icons::ARROW_U_UP_LEFT, label, color::TEXT_FAINT, j as isize + 1);
                }
            }
        });
        if done.is_empty() && undone.is_empty() {
            ui.label(RichText::new("No changes yet.").color(color::TEXT_FAINT).size(12.5));
        }
    })
    .response
    .on_hover_text(tip);
}

/// Floating banner at the bottom of the 3D view while a preview replaces the document.
fn preview_banner(ctx: &egui::Context, rect: egui::Rect, label: &str, actions: &mut Vec<Action>) {
    egui::Area::new(egui::Id::unique("preview-banner"))
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(egui::pos2(rect.center().x, rect.max.y - 16.0))
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(color::CARD.gamma_multiply(0.96))
                .stroke(egui::Stroke::new(1.0, color::INFO.gamma_multiply(0.6)))
                .corner_radius(10)
                .inner_margin(egui::Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::icon(icons::EYE, 16.0).color(color::INFO));
                        ui.label(RichText::new(format!("Preview: {label}")).strong());
                        ui.label(RichText::new("nothing changed yet").color(color::TEXT_DIM).size(12.0));
                        if label == REPLACE_PREVIEW && ui.button(format!("{}  Back to Replace", icons::SWAP)).clicked()
                        {
                            actions.push(Action::Preview(None));
                            actions.push(Action::Navigate(Page::Replace));
                        }
                        if ui.button(format!("{}  Close preview", icons::X)).clicked() {
                            actions.push(Action::Preview(None));
                        }
                    });
                });
        });
}

/// A short line between groups of the rail.
fn rail_separator(ui: &mut egui::Ui) {
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(28.0, 9.0), egui::Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0, color::BORDER));
    ui.add_space(4.0);
}

fn nav_button(ui: &mut egui::Ui, glyph: &str, selected: bool) -> egui::Response {
    let fg = if selected { color::ACCENT } else { color::TEXT_DIM };
    let button = egui::Button::new(theme::icon(glyph, 22.0).color(fg))
        .fill(if selected { color::ACCENT_DIM.gamma_multiply(0.6) } else { egui::Color32::TRANSPARENT })
        .stroke(egui::Stroke::NONE)
        .min_size(Vec2::splat(44.0));
    ui.add(button)
}

fn structure_blocks(doc: &Option<Document>) -> usize {
    doc.as_ref().map_or(0, |d| d.structure().block_count())
}

fn is_litematic(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("litematic"))
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Hooks for the offscreen UI snapshot test.
#[cfg(test)]
impl LitestudioApp {
    pub fn open_for_test(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.open(ctx, path);
    }

    pub fn navigate_for_test(&mut self, page: Page) {
        self.page = page;
    }

    pub fn replace_page_for_test(&mut self) -> &mut ReplacePage {
        &mut self.replace
    }

    /// Captures without the toasts over the 3D view.
    pub fn clear_toasts_for_test(&mut self) {
        self.notifications = Notifications::default();
    }

    pub fn prune_tool_for_test(&mut self) -> &mut PruneTool {
        &mut self.prune
    }

    pub fn split_tool_for_test(&mut self) -> &mut SplitTool {
        &mut self.split
    }

    pub fn progress_tool_for_test(&mut self) -> &mut ProgressTool {
        &mut self.progress
    }

    /// Run one frame of the progress tool so its background work advances
    /// even when it is not the visible tool.
    pub fn prune_busy_for_test(&self) -> bool {
        self.prune.is_busy_for_test()
    }

    /// Read a world on the progress page, around `center`.
    pub fn read_world_for_test(&mut self, ctx: &egui::Context, world: PathBuf, center: glam::IVec3) {
        let base = self.doc.as_ref().expect("a document").structure().clone();
        self.progress.read_world_for_test(ctx, &base, world, center);
    }

    pub fn progress_busy_for_test(&self) -> bool {
        self.progress.is_busy_for_test()
    }

    pub fn use_resources_for_test(&mut self, ctx: &egui::Context, sources: Vec<PathBuf>) {
        self.settings.flat_colours = false;
        self.resources.load(ctx, sources);
    }

    pub fn start_split_for_test(&mut self, ctx: &egui::Context) {
        let mut actions = Vec::new();
        let mut cx = PageContext {
            ctx: ctx.clone(),
            doc: self.doc.as_ref(),
            busy: false,
            viewport: &mut self.viewport,
            filters: &mut self.filters,
            gpu: &self.gpu,
            settings: &mut self.settings,
            resources: &mut self.resources,
            library: &self.library,
            tracker: &self.tracker,
            thumbnails: &mut self.thumbnails,
            actions: &mut actions,
        };
        self.split.start(&mut cx);
    }

    pub fn locate_for_test(&mut self, ctx: &egui::Context, request: crate::locator::LocateRequest, highlight: bool) {
        self.apply(ctx, vec![Action::Locate(request)]);
        if let Some(l) = &mut self.locator {
            l.highlight = highlight;
        }
    }

    pub fn close_locator_for_test(&mut self) {
        self.locator = None;
        self.viewport.set_highlight(None);
    }

    pub fn replace_page_busy_for_test(&self) -> bool {
        self.replace.colors_busy_for_test()
    }

    pub fn apply_for_test(&mut self, ctx: &egui::Context, actions: Vec<Action>) {
        self.apply(ctx, actions);
    }

    pub fn settings_page_for_test(&mut self) -> &mut SettingsPage {
        &mut self.settings_page
    }

    pub fn open_settings_for_test(&mut self, section: SettingsSection) {
        self.open_settings(Some(section));
    }

    pub fn page_for_test(&self) -> Page {
        self.page
    }

    pub fn library_for_test(&mut self) -> &mut Library {
        &mut self.library
    }

    pub fn projects_page_for_test(&mut self) -> &mut ProjectsPage {
        &mut self.projects_page
    }

    pub fn structure_for_test(&self) -> Arc<Structure> {
        self.doc.as_ref().expect("a document").structure().clone()
    }

    /// Nothing loading, meshing, splitting or baking.
    pub fn is_idle_for_test(&self) -> bool {
        self.work_save.is_none()
            && self.creating.is_empty()
            && self.loading.is_none()
            && self.view_job.is_none()
            && self.locator.as_ref().is_none_or(|l| !l.searching())
            && self.viewport.streaming_progress().is_none()
            && self.split.progress().is_none()
            && self.resources.busy_label().is_none()
    }
}
