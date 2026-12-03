//! Settings page: categories on the left, one row per setting on the right
//! (what it does on the left of the row, its control on the right). Changes
//! apply at once.

use std::path::PathBuf;

use eframe::egui::{self, Align, Layout, RichText, Vec2};

use crate::jobs::Job;
use crate::library::Library;
use crate::resources::{Resources, Status};
use crate::settings::Settings;
use crate::theme::{self, color};
use crate::{dialogs, icons};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsSection {
    #[default]
    General,
    View,
    Textures,
    Data,
    Shortcuts,
    About,
}

impl SettingsSection {
    const ALL: [SettingsSection; 6] = [
        SettingsSection::General,
        SettingsSection::View,
        SettingsSection::Textures,
        SettingsSection::Data,
        SettingsSection::Shortcuts,
        SettingsSection::About,
    ];

    fn title(self) -> &'static str {
        match self {
            SettingsSection::General => "General",
            SettingsSection::View => "3D view",
            SettingsSection::Textures => "Minecraft textures",
            SettingsSection::Data => "Data & privacy",
            SettingsSection::Shortcuts => "Keyboard shortcuts",
            SettingsSection::About => "About",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            SettingsSection::General => icons::SLIDERS_HORIZONTAL,
            SettingsSection::View => icons::CUBE,
            SettingsSection::Textures => icons::IMAGES,
            SettingsSection::Data => icons::FOLDER,
            SettingsSection::Shortcuts => icons::KEYBOARD,
            SettingsSection::About => icons::INFO,
        }
    }
}

/// Keyboard shortcuts, by group (also the F1 help).
pub const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "Files and history",
        &[
            ("Ctrl+O", "Open a schematic"),
            ("Ctrl+S", "Save the work (with its history)"),
            ("Ctrl+E", "Export the schematic (.litematic)"),
            ("Ctrl+Z / Ctrl+Shift+Z", "Undo / redo"),
        ],
    ),
    (
        "Pages",
        &[
            ("Ctrl+1 … 7", "Home, Inspector, Clean up, Replace, Progress, Split, Projects"),
            ("Ctrl+,", "Settings"),
            ("Ctrl+F", "Search the page"),
            ("F1", "Shortcuts help"),
            ("Esc", "Leave the settings, or stop picking a block"),
        ],
    ),
    (
        "3D view",
        &[
            ("V", "Switch between orbit and fly"),
            ("F", "Frame the build"),
            ("1 2 3 4", "Isometric, top, front, side view"),
            ("Page Up / Page Down", "Layer view: up / down"),
            ("Double click (orbit)", "Rotate around the clicked block"),
            ("Middle click / I", "Show only the hovered block type (or stop)"),
            ("Mouse wheel", "Zoom (orbit) or speed (fly)"),
        ],
    ),
    ("Fly mode", &[("WASD / ZQSD", "Move"), ("Space / Shift", "Up / down"), ("Ctrl", "Speed up")]),
];

const REPOSITORY: &str = "https://github.com/Survivatica/Survivatica";

/// What the search finds: (section, setting title as shown, other words).
const INDEX: &[(SettingsSection, &str, &str)] = &[
    (SettingsSection::General, "Interface size", "zoom scale text bigger smaller"),
    (SettingsSection::General, ".litematic files", "open double click file association default application"),
    (SettingsSection::View, "Field of view", "fov camera angle"),
    (SettingsSection::View, "Mouse sensitivity", "camera speed drag rotate"),
    (SettingsSection::View, "Ambient occlusion", "shadows depth rendering"),
    (SettingsSection::View, "Distance fog", "fog rendering far"),
    (SettingsSection::Textures, "Blocks drawn with", "flat colors textures appearance graphics"),
    (SettingsSection::Textures, "Another client", "jar minecraft version installation"),
    (SettingsSection::Textures, "Download from Mojang", "minecraft version download client"),
    (SettingsSection::Textures, "Resource packs", "pack zip textures"),
    (SettingsSection::Data, "Location", "data folder works projects statistics privacy backup move"),
    (SettingsSection::Data, "What it holds", "data works projects sessions statistics"),
    (SettingsSection::Shortcuts, "Keyboard shortcuts", "keys hotkeys keyboard"),
    (SettingsSection::About, "Check for updates at start-up", "update version new release"),
];

/// Settings matching `query` (every word found in the title, the other
/// words or the section name).
fn search(query: &str) -> Vec<(SettingsSection, &'static str)> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    INDEX
        .iter()
        .filter(|(section, title, more)| {
            let hay = format!("{} {title} {more}", section.title()).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .map(|(section, title, _)| (*section, *title))
        .collect()
}

fn highlight_id() -> egui::Id {
    egui::Id::unique("settings-highlight")
}

#[derive(Default)]
pub struct SettingsPage {
    pub section: SettingsSection,
    query: String,
    changed: bool,
    resources_changed: bool,
    version: String,
    pick_client: Option<Job<Option<PathBuf>>>,
    pick_pack: Option<Job<Option<PathBuf>>>,
    pick_data: Option<Job<Option<PathBuf>>>,
    /// New data folder asked for (`None` inside: back to the default).
    data_request: Option<Option<PathBuf>>,
    /// Survivatica opens `.litematic` files (checked when the page shows).
    associated: Option<bool>,
    assoc_check: Option<Job<bool>>,
    assoc_job: Option<Job<PathBuf>>,
    assoc_error: Option<String>,
    check_updates_now: bool,
}

/// One setting: title and explanation on the left, its control on the right.
fn row(ui: &mut egui::Ui, title: &str, help: &str, control: impl FnOnce(&mut egui::Ui)) {
    // The setting just found with the search: marked for a moment.
    let found = ui.ctx().data(|d| d.get_temp::<(String, f64)>(highlight_id()));
    let now = ui.input(|i| i.time);
    let lit = found.filter(|(t, at)| t == title && now - at < 2.5);
    let response = ui.horizontal(|ui| {
        let text_width = (ui.available_width() - 300.0).max(220.0);
        ui.vertical(|ui| {
            ui.set_width(text_width);
            ui.label(RichText::new(title).strong());
            if !help.is_empty() {
                ui.label(RichText::new(help).size(12.5).color(color::TEXT_DIM));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
    if let Some((_, at)) = lit {
        let fade = (1.0 - (now - at) / 2.5).clamp(0.0, 1.0) as f32;
        let rect = response.response.rect.expand(6.0);
        ui.painter().rect_stroke(
            rect,
            8,
            egui::Stroke::new(2.0, color::ACCENT.gamma_multiply(fade)),
            egui::StrokeKind::Outside,
        );
        if now - at < 0.1 {
            response.response.scroll_to_me(Some(Align::Center));
        }
        ui.ctx().request_repaint();
    }
}

/// A titled group of rows, separated by thin lines.
fn group(ui: &mut egui::Ui, title: &str, rows: impl FnOnce(&mut Rows)) {
    ui.label(RichText::new(title.to_uppercase()).size(11.5).strong().color(color::TEXT_DIM));
    ui.add_space(4.0);
    theme::card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let mut r = Rows { ui, first: true };
        rows(&mut r);
    });
    ui.add_space(18.0);
}

struct Rows<'a> {
    ui: &'a mut egui::Ui,
    first: bool,
}

impl Rows<'_> {
    fn add(&mut self, title: &str, help: &str, control: impl FnOnce(&mut egui::Ui)) {
        self.gap();
        row(self.ui, title, help, control);
    }

    /// Free content as a row (lists...).
    fn custom(&mut self, add: impl FnOnce(&mut egui::Ui)) {
        self.gap();
        add(self.ui);
    }

    fn gap(&mut self) {
        if !std::mem::take(&mut self.first) {
            self.ui.add_space(4.0);
            self.ui.separator();
            self.ui.add_space(4.0);
        }
    }
}

impl SettingsPage {
    #[cfg(test)]
    pub fn search_for_test(&mut self, query: &str) {
        self.query = query.to_owned();
    }

    /// View settings changed since the last call (FOV, sensitivity, scale…).
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Resource sources changed: reload textures.
    pub fn take_resources_changed(&mut self) -> bool {
        std::mem::take(&mut self.resources_changed)
    }

    /// "Check now" was clicked.
    pub fn take_check_updates(&mut self) -> bool {
        std::mem::take(&mut self.check_updates_now)
    }

    /// Another data folder was chosen.
    pub fn take_data_request(&mut self) -> Option<Option<PathBuf>> {
        self.data_request.take()
    }

    fn set_client(&mut self, settings: &mut Settings, jar: PathBuf) {
        let packs: Vec<PathBuf> = settings.resource_sources.iter().skip(1).cloned().collect();
        settings.resource_sources = std::iter::once(jar).chain(packs).collect();
        settings.flat_colours = false;
        self.resources_changed = true;
    }

    /// Collect the dialogs and background checks (every frame, shown or not).
    pub fn poll(&mut self, settings: &mut Settings, resources: &Resources) {
        // A dialog that returned (chosen, cancelled or failed) is done: forget
        // it, or its button would stay disabled.
        if let Some(r) = self.pick_data.as_mut().and_then(Job::poll) {
            self.pick_data = None;
            if let Ok(Some(path)) = r {
                self.data_request = Some(Some(path));
            }
        }
        if let Some(r) = self.pick_client.as_mut().and_then(Job::poll) {
            self.pick_client = None;
            if let Ok(Some(path)) = r {
                self.set_client(settings, path);
            }
        }
        if let Some(r) = self.pick_pack.as_mut().and_then(Job::poll) {
            self.pick_pack = None;
            if let Ok(Some(path)) = r {
                if settings.resource_sources.is_empty()
                    && let Some(i) = resources.installations.first()
                {
                    settings.resource_sources.push(i.jar.clone());
                }
                settings.resource_sources.push(path);
                self.resources_changed = true;
            }
        }
        if let Some(r) = self.assoc_check.as_mut().and_then(Job::poll) {
            self.assoc_check = None;
            self.associated = Some(r.unwrap_or(false));
        }
        if let Some(r) = self.assoc_job.as_mut().and_then(Job::poll) {
            self.assoc_job = None;
            match r {
                Ok(exe) => {
                    settings.associated_exe = Some(exe);
                    self.associated = Some(true);
                    self.assoc_error = None;
                }
                Err(e) => self.assoc_error = Some(e),
            }
        }
    }

    /// The page. Returns false when the user leaves it.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        settings: &mut Settings,
        resources: &mut Resources,
        library: &Library,
    ) -> bool {
        let ctx = ui.ctx().clone();
        let mut stay = !ctx.input(|i| i.key_pressed(egui::Key::Escape)) || ctx.egui_wants_keyboard_input();
        // Categories.
        egui::Panel::left("settings-sections")
            .exact_size(240.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(color::PANEL).inner_margin(egui::Margin::symmetric(14, 18)))
            .show(ui, |ui| {
                if ui.button(format!("{}  Back", icons::CARET_LEFT)).on_hover_text("Leave the settings (Esc)").clicked()
                {
                    stay = false;
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.label(theme::icon(icons::GEAR, 22.0).color(color::ACCENT));
                    ui.label(RichText::new("Settings").size(20.0).strong());
                });
                ui.add_space(12.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text(format!("{}  Search settings", icons::MAGNIFYING_GLASS))
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(10.0);
                if !self.query.trim().is_empty() {
                    let found = search(&self.query);
                    if found.is_empty() {
                        ui.label(RichText::new("Nothing found").color(color::TEXT_FAINT));
                    }
                    for (section, title) in found {
                        let mut text = egui::text::LayoutJob::default();
                        let font = |size| egui::FontId::proportional(size);
                        let style = |size, color| egui::TextFormat { font_id: font(size), color, ..Default::default() };
                        text.append(title, 0.0, style(13.5, color::TEXT));
                        text.append(&format!("\n{}", section.title()), 0.0, style(12.0, color::TEXT_FAINT));
                        let b = egui::Button::new(text)
                            .fill(egui::Color32::TRANSPARENT)
                            .min_size(Vec2::new(ui.available_width(), 40.0));
                        if ui.add(b).clicked() {
                            self.section = section;
                            self.query.clear();
                            let at = ui.input(|i| i.time);
                            ui.ctx().data_mut(|d| d.insert_temp(highlight_id(), (title.to_owned(), at)));
                        }
                    }
                    return;
                }
                for s in SettingsSection::ALL {
                    let selected = self.section == s;
                    let fg = if selected { color::ACCENT } else { color::TEXT };
                    let b =
                        egui::Button::new(RichText::new(format!("{}   {}", s.icon(), s.title())).color(fg).size(14.0))
                            .fill(if selected {
                                color::ACCENT_DIM.gamma_multiply(0.6)
                            } else {
                                egui::Color32::TRANSPARENT
                            })
                            .stroke(egui::Stroke::NONE)
                            .min_size(Vec2::new(ui.available_width(), 34.0));
                    if ui.add(b).clicked() {
                        self.section = s;
                    }
                }
            });
        egui::ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            ui.add_space(24.0);
            ui.horizontal(|ui| {
                ui.add_space(36.0);
                ui.vertical(|ui| {
                    ui.set_max_width((ui.available_width() - 36.0).min(860.0));
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(self.section.title()).size(24.0).strong());
                        if matches!(
                            self.section,
                            SettingsSection::General | SettingsSection::View | SettingsSection::About
                        ) {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .button(format!("{}  Reset to defaults", icons::ARROW_COUNTER_CLOCKWISE))
                                    .on_hover_text("Only the settings of this section")
                                    .clicked()
                                {
                                    self.reset(settings);
                                }
                            });
                        }
                    });
                    ui.add_space(14.0);
                    match self.section {
                        SettingsSection::General => self.general(ui, &ctx, settings),
                        SettingsSection::View => self.view(ui, settings),
                        SettingsSection::Textures => self.textures(ui, &ctx, settings, resources),
                        SettingsSection::Data => self.data(ui, &ctx, settings, library),
                        SettingsSection::Shortcuts => shortcuts(ui),
                        SettingsSection::About => self.about(ui, settings),
                    }
                });
            });
            ui.add_space(24.0);
        });
        stay
    }

    /// Back to the defaults, for the settings of the section shown.
    fn reset(&mut self, settings: &mut Settings) {
        let d = Settings::default();
        match self.section {
            SettingsSection::General => settings.ui_scale = d.ui_scale,
            SettingsSection::View => {
                settings.fov_degrees = d.fov_degrees;
                settings.mouse_sensitivity = d.mouse_sensitivity;
                settings.ambient_occlusion = d.ambient_occlusion;
                settings.fog = d.fog;
            }
            SettingsSection::About => settings.check_updates = d.check_updates,
            _ => return,
        }
        self.changed = true;
    }

    fn general(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, settings: &mut Settings) {
        if self.associated.is_none() && self.assoc_check.is_none() {
            self.assoc_check = Some(Job::spawn("Checking file associations", ctx, |_| {
                Ok(crate::file_assoc::current_exe().is_some_and(|exe| crate::file_assoc::is_registered(&exe)))
            }));
        }
        group(ui, "Interface", |r| {
            r.add("Interface size", "Text and controls everywhere in the app.", |ui| {
                let s = egui::Slider::new(&mut settings.ui_scale, 0.75..=1.75)
                    .custom_formatter(|v, _| format!("{:.0} %", v * 100.0));
                let resp = ui.add(s);
                // Applied when the drag ends, so the slider does not move under the cursor.
                self.changed |= resp.drag_stopped() || (resp.changed() && !resp.dragged());
            });
        });
        group(ui, "Files", |r| {
            let help = match self.associated {
                Some(true) => "Double-clicking a .litematic file opens it in Survivatica.",
                _ => "Open your schematics from the file manager with a double click. For your user account only.",
            };
            r.add(".litematic files", help, |ui| {
                let busy = self.assoc_job.is_some() || self.associated.is_none();
                let label = if self.associated == Some(true) { "Register again" } else { "Open them with Survivatica" };
                if ui
                    .add_enabled(!busy, egui::Button::new(format!("{}  {label}", icons::FILES)))
                    .on_hover_text(
                        "On Windows, if another app was chosen in “Open with” before, pick Survivatica there once.",
                    )
                    .clicked()
                {
                    self.assoc_job = Some(Job::spawn("Associating .litematic files", ctx, |_| {
                        let exe = crate::file_assoc::current_exe().ok_or("can't find Survivatica's executable")?;
                        crate::file_assoc::register(&exe)?;
                        Ok(exe)
                    }));
                }
                if self.associated == Some(true) {
                    ui.label(theme::icon(icons::CHECK_CIRCLE, 18.0).color(color::ACCENT));
                }
            });
            if let Some(e) = &self.assoc_error {
                r.custom(|ui| {
                    ui.label(RichText::new(e).color(color::ERROR));
                });
            }
        });
    }

    fn view(&mut self, ui: &mut egui::Ui, settings: &mut Settings) {
        group(ui, "Camera", |r| {
            r.add("Field of view", "Wider shows more around the build, narrower looks flatter.", |ui| {
                self.changed |=
                    ui.add(egui::Slider::new(&mut settings.fov_degrees, 40.0..=100.0).suffix("°")).changed();
            });
            r.add("Mouse sensitivity", "How fast the view turns when dragging.", |ui| {
                self.changed |=
                    ui.add(egui::Slider::new(&mut settings.mouse_sensitivity, 0.2..=3.0).max_decimals(1)).changed();
            });
        });
        group(ui, "Rendering", |r| {
            r.add("Ambient occlusion", "Soft shadows in corners: depth is easier to read.", |ui| {
                self.changed |= ui
                    .add(
                        egui::Slider::new(&mut settings.ambient_occlusion, 0.0..=1.0)
                            .custom_formatter(|v, _| format!("{:.0} %", v * 100.0)),
                    )
                    .changed();
            });
            r.add("Distance fog", "Fades far blocks, like in the game.", |ui| {
                theme::toggle(ui, &mut settings.fog);
            });
        });
    }

    fn textures(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, settings: &mut Settings, resources: &mut Resources) {
        ui.label(
            RichText::new(
                "Survivatica ships no Mojang assets: textures, models and icons are read from your Minecraft \
                 installation or downloaded from the official servers.",
            )
            .color(color::TEXT_DIM),
        );
        ui.add_space(14.0);
        group(ui, "Appearance", |r| {
            let (glyph, c, text) = match &resources.status {
                Status::Ready if !settings.flat_colours => (icons::CHECK_CIRCLE, color::ACCENT, resources.describe()),
                Status::Failed(e) => (icons::WARNING, color::ERROR, e.clone()),
                Status::Loading => (icons::ARROWS_CLOCKWISE, color::INFO, "Loading…".to_owned()),
                _ => (icons::PALETTE, color::TEXT_DIM, "Flat colors".to_owned()),
            };
            r.custom(|ui| {
                ui.horizontal(|ui| {
                    ui.label(theme::icon(glyph, 16.0).color(c));
                    ui.label(RichText::new(text).color(c));
                });
            });
            r.add("Blocks drawn with", "Flat colours are lighter on small graphics cards.", |ui| {
                let mut flat = settings.flat_colours;
                // Right to left: the first option ends up last.
                theme::segmented(ui, &mut flat, &[(true, "Flat colors"), (false, "Minecraft textures")]);
                if flat != settings.flat_colours {
                    settings.flat_colours = flat;
                    self.resources_changed = true;
                }
            });
        });
        group(ui, "Minecraft version", |r| {
            let current = settings.resource_sources.first().cloned();
            if resources.installations.is_empty() {
                r.custom(|ui| {
                    ui.label(RichText::new("No Minecraft installation found on this computer.").color(color::TEXT_DIM));
                });
            }
            for i in resources.installations.clone() {
                let active = current.as_ref() == Some(&i.jar) && !settings.flat_colours;
                r.add(&format!("Minecraft {}", i.version), &i.source, |ui| {
                    if active {
                        ui.label(RichText::new("In use").color(color::ACCENT));
                        ui.label(theme::icon(icons::CHECK_CIRCLE, 16.0).color(color::ACCENT));
                    } else if ui.button("Use").clicked() {
                        self.set_client(settings, i.jar.clone());
                    }
                });
            }
            r.add("Another client", "A Minecraft client .jar anywhere on this computer.", |ui| {
                if ui
                    .add_enabled(
                        self.pick_client.is_none(),
                        egui::Button::new(format!("{}  Choose…", icons::FOLDER_OPEN)),
                    )
                    .clicked()
                {
                    self.pick_client = Some(dialogs::open_resource(ctx));
                }
            });
            let cache = litestudio_assets::install::cache_dir();
            let help = format!("The official client from Mojang's servers (about 30 MB), kept in {}.", cache.display());
            r.add("Download from Mojang", &help, |ui| match &resources.versions {
                None => {
                    if ui.button(format!("{}  Show versions", icons::DOWNLOAD_SIMPLE)).clicked() {
                        resources.refresh_versions(ctx);
                    }
                }
                Some(versions) => {
                    if self.version.is_empty()
                        && let Some(v) = versions.first()
                    {
                        self.version = v.clone();
                    }
                    let downloading = resources.download.is_some();
                    let download = ui
                        .add_enabled(!downloading, egui::Button::new(format!("{}  Download", icons::DOWNLOAD_SIMPLE)))
                        .clicked();
                    egui::ComboBox::from_id_salt("mc-version").selected_text(&self.version).height(300.0).show_ui(
                        ui,
                        |ui| {
                            for v in versions {
                                ui.selectable_value(&mut self.version, v.clone(), v);
                            }
                        },
                    );
                    if download {
                        resources.start_download(ctx, self.version.clone());
                    }
                }
            });
            if let Some(job) = &resources.download {
                let progress = job.progress();
                let mut cancel = false;
                r.custom(|ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::ProgressBar::new(progress).show_percentage().desired_width(320.0));
                        cancel = ui.button("Cancel").clicked();
                    });
                });
                if cancel {
                    job.cancel();
                }
            }
        });
        group(ui, "Resource packs", |r| {
            r.add("Resource packs", "Applied on top of the client; the last one in the list wins.", |ui| {
                if ui
                    .add_enabled(
                        self.pick_pack.is_none(),
                        egui::Button::new(format!("{}  Add a pack (.zip)…", icons::PLUS)),
                    )
                    .clicked()
                {
                    self.pick_pack = Some(dialogs::open_resource(ctx));
                }
            });
            let mut remove = None;
            for (i, p) in settings.resource_sources.iter().enumerate().skip(1) {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                r.add(&format!("{}  {name}", icons::PACKAGE), &p.display().to_string(), |ui| {
                    if ui.button(format!("{}  Remove", icons::X)).clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                settings.resource_sources.remove(i);
                self.resources_changed = true;
            }
        });
    }

    fn data(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, settings: &Settings, library: &Library) {
        ui.label(
            RichText::new(
                "Saved works, projects and statistics are kept in one folder. Everything stays on this computer: \
                 nothing is ever sent anywhere.",
            )
            .color(color::TEXT_DIM),
        );
        ui.add_space(14.0);
        group(ui, "Data folder", |r| {
            let place = match (library.root(), &library.error) {
                (Some(root), _) => root.display().to_string(),
                (None, Some(e)) => e.clone(),
                (None, None) => String::new(),
            };
            r.add("Location", &place, |ui| {
                if settings.data_dir.is_some()
                    && ui.button("Default").on_hover_text(crate::library::default_dir().display().to_string()).clicked()
                {
                    self.data_request = Some(None);
                }
                if let Some(root) = library.root()
                    && ui
                        .button(format!("{}  Show", icons::ARROW_SQUARE_OUT))
                        .on_hover_text("Open it in the file manager")
                        .clicked()
                {
                    crate::library::reveal(root);
                }
                if ui
                    .add_enabled(
                        self.pick_data.is_none(),
                        egui::Button::new(format!("{}  Change…", icons::FOLDER_OPEN)),
                    )
                    .on_hover_text(
                        "Your data is copied to the new folder unless it already holds some (the old folder is kept)",
                    )
                    .clicked()
                {
                    self.pick_data = Some(dialogs::pick_folder(ctx));
                }
            });
            let s = &library.stats;
            r.add(
                "What it holds",
                "Saved works with their history, projects with their readings and sessions, usage counts.",
                |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} works · {} projects · {} sessions",
                            theme::format_count(s.works),
                            theme::format_count(s.projects),
                            theme::format_count(s.sessions)
                        ))
                        .color(color::TEXT_DIM),
                    );
                },
            );
        });
    }

    fn about(&mut self, ui: &mut egui::Ui, settings: &mut Settings) {
        group(ui, "Survivatica", |r| {
            r.add(
                &format!("{} {}", crate::branding::NAME, crate::update::CURRENT),
                "Get your Litematica schematics ready to build in survival.",
                |ui| {
                    if ui.button(format!("{}  Check for updates", icons::ARROWS_CLOCKWISE)).clicked() {
                        self.check_updates_now = true;
                    }
                    ui.hyperlink_to(format!("{}  Project page", icons::ARROW_SQUARE_OUT), REPOSITORY);
                },
            );
            r.add(
                "Check for updates at start-up",
                "Asks the project's releases page on GitHub whether a new version exists (nothing else is sent).",
                |ui| {
                    theme::toggle(ui, &mut settings.check_updates);
                },
            );
        });
        group(ui, "Credits", |r| {
            r.add("Icons", "Phosphor Icons (MIT).", |ui| {
                ui.hyperlink_to("phosphoricons.com", "https://phosphoricons.com");
            });
            r.add(
                "Minecraft",
                "Not affiliated with Mojang or Microsoft. No game asset is shipped with the app.",
                |_| {},
            );
        });
    }
}

fn shortcuts(ui: &mut egui::Ui) {
    for (title, keys) in SHORTCUTS {
        ui.label(RichText::new(title.to_uppercase()).size(11.5).strong().color(color::TEXT_DIM));
        ui.add_space(4.0);
        theme::card(ui, |ui| {
            egui::Grid::new(("shortcuts", *title)).num_columns(2).striped(true).spacing(Vec2::new(24.0, 8.0)).show(
                ui,
                |ui| {
                    for (key, what) in *keys {
                        ui.label(RichText::new(*key).monospace().color(color::ACCENT));
                        ui.label(*what);
                        ui.end_row();
                    }
                },
            );
        });
        ui.add_space(18.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_settings_by_any_word() {
        assert_eq!(search("fov"), vec![(SettingsSection::View, "Field of view")]);
        assert_eq!(search("  "), vec![]);
        assert!(search("folder").iter().any(|(s, _)| *s == SettingsSection::Data));
        assert!(search("minecraft version").iter().all(|(s, _)| *s == SettingsSection::Textures));
        assert!(search("nothing like this").is_empty());
    }
}
