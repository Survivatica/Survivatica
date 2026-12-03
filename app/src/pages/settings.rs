//! Settings window: Minecraft resources, rendering, controls, interface.

use std::path::PathBuf;

use eframe::egui::{self, Align, Layout, RichText};

use crate::jobs::Job;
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

    /// "Vérifier maintenant" was clicked.
    pub fn take_check_updates(&mut self) -> bool {
        std::mem::take(&mut self.check_updates_now)
    }

    fn set_client(&mut self, settings: &mut Settings, jar: PathBuf) {
        let packs: Vec<PathBuf> = settings.resource_sources.iter().skip(1).cloned().collect();
        settings.resource_sources = std::iter::once(jar).chain(packs).collect();
        settings.flat_colours = false;
        self.resources_changed = true;
    }

    pub fn show(&mut self, ctx: &egui::Context, settings: &mut Settings, resources: &mut Resources) {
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
        egui::Window::new(format!("{}  Paramètres", icons::GEAR))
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
                    self.about(ui, settings);
                });
            });
        self.open = open;
    }

    fn textures(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, settings: &mut Settings, resources: &mut Resources) {
        theme::section_title(ui, icons::IMAGES, "Textures Minecraft");
        theme::card(ui, |ui| {
            ui.label(
                RichText::new(
                    "Survivatica n'embarque aucune ressource de Mojang : les textures, modèles et icônes sont lus \
                     depuis ton installation de Minecraft ou téléchargés depuis les serveurs officiels.",
                )
                .color(color::TEXT_DIM)
                .size(12.5),
            );
            ui.add_space(6.0);
            let status = match &resources.status {
                Status::Ready if !settings.flat_colours => (icons::CHECK_CIRCLE, color::ACCENT, resources.describe()),
                Status::Failed(e) => (icons::WARNING, color::ERROR, e.clone()),
                Status::Loading => (icons::ARROWS_CLOCKWISE, color::INFO, "Chargement…".to_owned()),
                _ => (icons::PALETTE, color::TEXT_DIM, "Couleurs unies".to_owned()),
            };
            ui.horizontal(|ui| {
                ui.label(theme::icon(status.0, 16.0).color(status.1));
                ui.label(RichText::new(status.2).color(status.1));
            });
            let mut flat = settings.flat_colours;
            ui.horizontal(|ui| {
                ui.radio_value(&mut flat, false, "Textures Minecraft");
                ui.radio_value(&mut flat, true, "Couleurs unies (plus léger)");
            });
            if flat != settings.flat_colours {
                settings.flat_colours = flat;
                self.resources_changed = true;
            }

            ui.add_space(8.0);
            ui.label(RichText::new("Installations trouvées").strong());
            if resources.installations.is_empty() {
                ui.label(
                    RichText::new("Aucune installation de Minecraft trouvée sur cet ordinateur.")
                        .color(color::TEXT_DIM),
                );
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
                        if !active && ui.button("Utiliser").clicked() {
                            self.set_client(settings, i.jar.clone());
                        }
                    });
                });
            }
            ui.horizontal(|ui| {
                if ui.button(format!("{}  Choisir un client .jar…", icons::FOLDER_OPEN)).clicked()
                    && self.pick_client.is_none()
                {
                    self.pick_client = Some(dialogs::open_resource(ctx));
                }
            });

            ui.add_space(8.0);
            ui.label(RichText::new("Télécharger depuis Mojang").strong());
            ui.label(
                RichText::new(format!(
                    "Le client officiel est téléchargé depuis les serveurs de Mojang (environ 30 Mo) et gardé dans {}.",
                    litestudio_assets::install::cache_dir().display()
                ))
                .color(color::TEXT_DIM)
                .size(12.0),
            );
            ui.horizontal(|ui| match &resources.versions {
                None => {
                    if ui.button(format!("{}  Voir les versions disponibles", icons::DOWNLOAD_SIMPLE)).clicked() {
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
                        .add_enabled(
                            !downloading,
                            egui::Button::new(format!("{}  Télécharger", icons::DOWNLOAD_SIMPLE)),
                        )
                        .clicked()
                    {
                        resources.start_download(ctx, self.version.clone());
                    }
                }
            });
            if let Some(job) = &resources.download {
                ui.horizontal(|ui| {
                    ui.add(egui::ProgressBar::new(job.progress()).show_percentage().desired_width(260.0));
                    if ui.button("Annuler").clicked() {
                        job.cancel();
                    }
                });
            }

            ui.add_space(8.0);
            ui.label(RichText::new("Resource packs").strong());
            ui.label(
                RichText::new("Appliqués par-dessus le client, le dernier de la liste gagne.")
                    .color(color::TEXT_DIM)
                    .size(12.0),
            );
            let mut remove = None;
            for (i, p) in settings.resource_sources.iter().enumerate().skip(1) {
                ui.horizontal(|ui| {
                    ui.label(theme::icon(icons::PACKAGE, 15.0));
                    ui.label(p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(icons::X).on_hover_text("Retirer").clicked() {
                            remove = Some(i);
                        }
                    });
                });
            }
            if let Some(i) = remove {
                settings.resource_sources.remove(i);
                self.resources_changed = true;
            }
            if ui.button(format!("{}  Ajouter un resource pack (.zip)…", icons::FOLDER_OPEN)).clicked()
                && self.pick_pack.is_none()
            {
                self.pick_pack = Some(dialogs::open_resource(ctx));
            }
        });
    }

    fn about(&mut self, ui: &mut egui::Ui, settings: &mut Settings) {
        theme::section_title(ui, icons::INFO, "À propos");
        theme::card(ui, |ui| {
            ui.label(RichText::new(format!("{} {}", crate::branding::NAME, crate::update::CURRENT)).strong());
            ui.checkbox(&mut settings.check_updates, "Chercher une nouvelle version au démarrage")
                .on_hover_text("Interroge la page des releases du projet sur GitHub (rien d'autre n'est envoyé).");
            if ui.button(format!("{}  Vérifier maintenant", icons::ARROWS_CLOCKWISE)).clicked() {
                self.check_updates_now = true;
            }
        });
    }

    fn rendering(&mut self, ui: &mut egui::Ui, settings: &mut Settings) {
        theme::section_title(ui, icons::SLIDERS_HORIZONTAL, "Vue et contrôles");
        theme::card(ui, |ui| {
            egui::Grid::new("view-settings").num_columns(2).spacing(egui::vec2(16.0, 8.0)).show(ui, |ui| {
                ui.label("Champ de vision");
                self.changed |=
                    ui.add(egui::Slider::new(&mut settings.fov_degrees, 40.0..=100.0).suffix("°")).changed();
                ui.end_row();
                ui.label("Sensibilité de la souris");
                self.changed |=
                    ui.add(egui::Slider::new(&mut settings.mouse_sensitivity, 0.2..=3.0).max_decimals(1)).changed();
                ui.end_row();
                ui.label("Occlusion ambiante");
                self.changed |=
                    ui.add(egui::Slider::new(&mut settings.ambient_occlusion, 0.0..=1.0).show_value(false)).changed();
                ui.end_row();
                ui.label("Brouillard de distance");
                ui.checkbox(&mut settings.fog, "");
                ui.end_row();
                ui.label("Taille de l'interface");
                let r = ui.add(
                    egui::Slider::new(&mut settings.ui_scale, 0.75..=1.75)
                        .custom_formatter(|v, _| format!("{:.0} %", v * 100.0)),
                );
                // Apply when the drag ends, so the slider does not move under the cursor.
                self.changed |= r.drag_stopped() || (r.changed() && !r.dragged());
                ui.end_row();
            });
        });
    }
}
