//! Settings window: Minecraft resources, rendering, controls, interface.

use std::path::PathBuf;

use eframe::egui::{self, Align, Layout, RichText};

use crate::jobs::Job;
use crate::library::Library;
use crate::resources::{Resources, Status};
use crate::settings::Settings;
use crate::theme::{self, color};
use crate::{dialogs, icons};

#[derive(Default)]
pub struct SettingsWindow {
    pub open: bool,
    changed: bool,
    resources_changed: bool,
    version: String,
    pick_client: Option<Job<Option<PathBuf>>>,
    pick_pack: Option<Job<Option<PathBuf>>>,
    pick_data: Option<Job<Option<PathBuf>>>,
    /// New data folder asked for (`None` inside: back to the default).
    data_request: Option<Option<PathBuf>>,
    /// Survivatica opens `.litematic` files (checked when the window opens).
    associated: Option<bool>,
    assoc_check: Option<Job<bool>>,
    assoc_job: Option<Job<PathBuf>>,
    assoc_error: Option<String>,
    check_updates_now: bool,
}

impl SettingsWindow {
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

    pub fn show(&mut self, ctx: &egui::Context, settings: &mut Settings, resources: &mut Resources, library: &Library) {
        if let Some(r) = self.pick_data.as_mut().and_then(Job::poll) {
            self.pick_data = None;
            if let Ok(Some(path)) = r {
                self.data_request = Some(Some(path));
            }
        }
        // A dialog that returned (chosen, cancelled or failed) is done: forget
        // it, or its button would stay disabled.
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
        if !self.open {
            return;
        }
        let mut open = self.open;
        egui::Window::new(format!("{}  Settings", icons::GEAR))
            .open(&mut open)
            .default_width(560.0)
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(640.0).show(ui, |ui| {
                    self.textures(ui, ctx, settings, resources);
                    ui.add_space(12.0);
                    self.rendering(ui, settings);
                    ui.add_space(12.0);
                    self.data_folder(ui, ctx, settings, library);
                    ui.add_space(12.0);
                    self.files(ui, ctx, settings);
                    ui.add_space(12.0);
                    self.about(ui, settings);
                });
            });
        self.open = open;
    }

    fn files(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, settings: &mut Settings) {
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
        if self.associated.is_none() && self.assoc_check.is_none() {
            self.assoc_check = Some(Job::spawn("Checking file associations", ctx, |_| {
                Ok(crate::file_assoc::current_exe().is_some_and(|exe| crate::file_assoc::is_registered(&exe)))
            }));
        }
        theme::section_title(ui, icons::FILES, "Files");
        theme::card(ui, |ui| {
            ui.horizontal(|ui| match self.associated {
                Some(true) => {
                    ui.label(theme::icon(icons::CHECK_CIRCLE, 16.0).color(color::ACCENT));
                    ui.label("Double-clicking a .litematic file opens it in Survivatica.");
                }
                Some(false) => {
                    ui.label(
                        RichText::new("Open your .litematic files with a double click in Survivatica.")
                            .color(color::TEXT_DIM),
                    );
                }
                None => {
                    ui.spinner();
                }
            });
            ui.add_space(4.0);
            let busy = self.assoc_job.is_some();
            let label =
                if self.associated == Some(true) { "Register again" } else { "Open .litematic files with Survivatica" };
            if ui
                .add_enabled(!busy, egui::Button::new(format!("{}  {label}", icons::FILES)))
                .on_hover_text(
                    "For your user account only. On Windows, if another app was chosen in “Open with” before, \
                     pick Survivatica there once.",
                )
                .clicked()
            {
                self.assoc_job = Some(Job::spawn("Associating .litematic files", ctx, |_| {
                    let exe = crate::file_assoc::current_exe().ok_or("can't find Survivatica's executable")?;
                    crate::file_assoc::register(&exe)?;
                    Ok(exe)
                }));
            }
            if let Some(e) = &self.assoc_error {
                ui.label(RichText::new(e).color(color::ERROR));
            }
        });
    }

    fn data_folder(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, settings: &Settings, library: &Library) {
        theme::section_title(ui, icons::FOLDER, "Data folder");
        theme::card(ui, |ui| {
            ui.label(
                RichText::new("Saved works, projects and statistics. Everything stays on this computer.")
                    .color(color::TEXT_DIM),
            );
            ui.add_space(4.0);
            match (library.root(), &library.error) {
                (Some(root), _) => {
                    ui.label(RichText::new(root.display().to_string()).monospace().size(12.5));
                }
                (None, Some(e)) => {
                    ui.label(RichText::new(e).color(color::ERROR));
                }
                (None, None) => {}
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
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
                if let Some(root) = library.root()
                    && ui
                        .button(format!("{}  Show", icons::ARROW_SQUARE_OUT))
                        .on_hover_text("Open it in the file manager")
                        .clicked()
                {
                    crate::library::reveal(root);
                }
                if settings.data_dir.is_some()
                    && ui.button("Default").on_hover_text(crate::library::default_dir().display().to_string()).clicked()
                {
                    self.data_request = Some(None);
                }
            });
        });
    }

    fn textures(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, settings: &mut Settings, resources: &mut Resources) {
        theme::section_title(ui, icons::IMAGES, "Minecraft textures");
        theme::card(ui, |ui| {
            ui.label(
                RichText::new(
                    "Survivatica ships no Mojang assets: textures, models and icons are read from your \
                     Minecraft installation or downloaded from the official servers.",
                )
                .color(color::TEXT_DIM)
                .size(12.5),
            );
            ui.add_space(6.0);
            let status = match &resources.status {
                Status::Ready if !settings.flat_colours => (icons::CHECK_CIRCLE, color::ACCENT, resources.describe()),
                Status::Failed(e) => (icons::WARNING, color::ERROR, e.clone()),
                Status::Loading => (icons::ARROWS_CLOCKWISE, color::INFO, "Loading…".to_owned()),
                _ => (icons::PALETTE, color::TEXT_DIM, "Flat colors".to_owned()),
            };
            ui.horizontal(|ui| {
                ui.label(theme::icon(status.0, 16.0).color(status.1));
                ui.label(RichText::new(status.2).color(status.1));
            });
            let mut flat = settings.flat_colours;
            ui.horizontal(|ui| {
                ui.radio_value(&mut flat, false, "Minecraft textures");
                ui.radio_value(&mut flat, true, "Flat colors (lighter)");
            });
            if flat != settings.flat_colours {
                settings.flat_colours = flat;
                self.resources_changed = true;
            }

            ui.add_space(8.0);
            ui.label(RichText::new("Installations found").strong());
            if resources.installations.is_empty() {
                ui.label(RichText::new("No Minecraft installation found on this computer.").color(color::TEXT_DIM));
            }
            let current = settings.resource_sources.first().cloned();
            let installs = resources.installations.clone();
            for i in installs {
                ui.horizontal(|ui| {
                    let active = current.as_ref() == Some(&i.jar) && !settings.flat_colours;
                    ui.label(
                        theme::icon(if active { icons::CHECK_CIRCLE } else { icons::CUBE }, 15.0).color(if active {
                            color::ACCENT
                        } else {
                            color::TEXT_DIM
                        }),
                    );
                    ui.label(RichText::new(format!("Minecraft {}", i.version)).strong());
                    ui.label(RichText::new(&i.source).color(color::TEXT_DIM).size(12.5));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !active && ui.button("Use").clicked() {
                            self.set_client(settings, i.jar.clone());
                        }
                    });
                });
            }
            ui.horizontal(|ui| {
                if ui.button(format!("{}  Choose a client .jar…", icons::FOLDER_OPEN)).clicked()
                    && self.pick_client.is_none()
                {
                    self.pick_client = Some(dialogs::open_resource(ctx));
                }
            });

            ui.add_space(8.0);
            ui.label(RichText::new("Download from Mojang").strong());
            ui.label(
                RichText::new(format!(
                    "The official client is downloaded from Mojang's servers (about 30 MB) and kept in {}.",
                    litestudio_assets::install::cache_dir().display()
                ))
                .color(color::TEXT_DIM)
                .size(12.0),
            );
            ui.horizontal(|ui| match &resources.versions {
                None => {
                    if ui.button(format!("{}  Show available versions", icons::DOWNLOAD_SIMPLE)).clicked() {
                        resources.refresh_versions(ctx);
                    }
                }
                Some(versions) => {
                    if self.version.is_empty()
                        && let Some(v) = versions.first()
                    {
                        self.version = v.clone();
                    }
                    egui::ComboBox::from_id_salt("mc-version").selected_text(&self.version).height(300.0).show_ui(
                        ui,
                        |ui| {
                            for v in versions {
                                ui.selectable_value(&mut self.version, v.clone(), v);
                            }
                        },
                    );
                    let downloading = resources.download.is_some();
                    if ui
                        .add_enabled(!downloading, egui::Button::new(format!("{}  Download", icons::DOWNLOAD_SIMPLE)))
                        .clicked()
                    {
                        resources.start_download(ctx, self.version.clone());
                    }
                }
            });
            if let Some(job) = &resources.download {
                ui.horizontal(|ui| {
                    ui.add(egui::ProgressBar::new(job.progress()).show_percentage().desired_width(260.0));
                    if ui.button("Cancel").clicked() {
                        job.cancel();
                    }
                });
            }

            ui.add_space(8.0);
            ui.label(RichText::new("Resource packs").strong());
            ui.label(
                RichText::new("Applied on top of the client; the last one in the list wins.")
                    .color(color::TEXT_DIM)
                    .size(12.0),
            );
            let mut remove = None;
            for (i, p) in settings.resource_sources.iter().enumerate().skip(1) {
                ui.horizontal(|ui| {
                    ui.label(theme::icon(icons::PACKAGE, 15.0));
                    ui.label(p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(icons::X).on_hover_text("Remove").clicked() {
                            remove = Some(i);
                        }
                    });
                });
            }
            if let Some(i) = remove {
                settings.resource_sources.remove(i);
                self.resources_changed = true;
            }
            if ui.button(format!("{}  Add a resource pack (.zip)…", icons::FOLDER_OPEN)).clicked()
                && self.pick_pack.is_none()
            {
                self.pick_pack = Some(dialogs::open_resource(ctx));
            }
        });
    }

    fn about(&mut self, ui: &mut egui::Ui, settings: &mut Settings) {
        theme::section_title(ui, icons::INFO, "About");
        theme::card(ui, |ui| {
            ui.label(RichText::new(format!("{} {}", crate::branding::NAME, crate::update::CURRENT)).strong());
            ui.checkbox(&mut settings.check_updates, "Check for a new version at start-up")
                .on_hover_text("Queries the project's releases page on GitHub (nothing else is sent).");
            if ui.button(format!("{}  Check now", icons::ARROWS_CLOCKWISE)).clicked() {
                self.check_updates_now = true;
            }
        });
    }

    fn rendering(&mut self, ui: &mut egui::Ui, settings: &mut Settings) {
        theme::section_title(ui, icons::SLIDERS_HORIZONTAL, "View and controls");
        theme::card(ui, |ui| {
            egui::Grid::new("view-settings").num_columns(2).spacing(egui::vec2(16.0, 8.0)).show(ui, |ui| {
                ui.label("Field of view");
                self.changed |=
                    ui.add(egui::Slider::new(&mut settings.fov_degrees, 40.0..=100.0).suffix("°")).changed();
                ui.end_row();
                ui.label("Mouse sensitivity");
                self.changed |=
                    ui.add(egui::Slider::new(&mut settings.mouse_sensitivity, 0.2..=3.0).max_decimals(1)).changed();
                ui.end_row();
                ui.label("Ambient occlusion");
                self.changed |=
                    ui.add(egui::Slider::new(&mut settings.ambient_occlusion, 0.0..=1.0).show_value(false)).changed();
                ui.end_row();
                ui.label("Distance fog");
                ui.checkbox(&mut settings.fog, "");
                ui.end_row();
                ui.label("Interface size");
                let r = ui.add(
                    egui::Slider::new(&mut settings.ui_scale, 0.75..=1.75)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                );
                // Apply when the drag ends, so the slider does not move under the cursor.
                self.changed |= r.drag_stopped() || (r.changed() && !r.dragged());
                ui.end_row();
            });
        });
    }
}
