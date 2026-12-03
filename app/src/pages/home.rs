//! Welcome page: open a file, recent files, what the app can do.

use eframe::egui::{self, Align, Layout, RichText, Sense, Vec2};

use super::{Action, Page, PageContext};
use crate::icons;
use crate::theme::{self, color};

pub fn show(ui: &mut egui::Ui, cx: &mut PageContext) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.add_space(48.0);
        let width = ui.available_width().min(860.0);
        ui.vertical_centered(|ui| {
            ui.set_max_width(width);
            ui.add(egui::Image::new(&cx.resources.logo).fit_to_exact_size(Vec2::splat(96.0)));
            ui.add_space(8.0);
            ui.label(RichText::new(crate::branding::NAME).size(34.0).strong());
            ui.label(
                RichText::new("Visualise et prépare tes schematics Litematica pour la survie")
                    .size(16.0)
                    .color(color::TEXT_DIM),
            );
            ui.label(RichText::new(format!("version {}", crate::update::CURRENT)).size(12.0).color(color::TEXT_FAINT));
            ui.add_space(20.0);
            if theme::primary_button(ui, format!("{}  Ouvrir un fichier .litematic", icons::FOLDER_OPEN)).clicked() {
                cx.push(Action::OpenDialog);
            }
            ui.add_space(6.0);
            ui.label(RichText::new("ou glisse-dépose un fichier dans la fenêtre").color(color::TEXT_FAINT).size(12.5));
        });

        ui.add_space(36.0);
        ui.vertical_centered(|ui| {
            ui.set_max_width(width);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                textures(ui, cx);
                ui.add_space(20.0);
                recent_files(ui, cx);
                ui.add_space(20.0);
                features(ui);
            });
        });
        ui.add_space(32.0);
    });
}

fn textures(ui: &mut egui::Ui, cx: &mut PageContext) {
    use crate::resources::Status;
    theme::section_title(ui, icons::IMAGES, "Textures Minecraft");
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            let (glyph, c, text) = match &cx.resources.status {
                _ if cx.settings.flat_colours => {
                    (icons::PALETTE, color::TEXT_DIM, "Couleurs unies (choisi dans les paramètres)".to_owned())
                }
                Status::Ready => (icons::CHECK_CIRCLE, color::ACCENT, format!("Prêtes : {}", cx.resources.describe())),
                Status::Loading => (icons::ARROWS_CLOCKWISE, color::INFO, "Chargement…".to_owned()),
                Status::Failed(e) => (icons::WARNING, color::ERROR, e.clone()),
                Status::Flat => (
                    icons::WARNING,
                    color::WARNING,
                    "Aucune installation de Minecraft trouvée : rendu en couleurs unies.".to_owned(),
                ),
            };
            ui.label(theme::icon(glyph, 18.0).color(c));
            ui.label(RichText::new(text).color(c));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(format!("{}  Configurer", icons::GEAR)).clicked() {
                    cx.push(Action::OpenSettings);
                }
            });
        });
    });
}

fn recent_files(ui: &mut egui::Ui, cx: &mut PageContext) {
    theme::section_title(ui, icons::CLOCK_COUNTER_CLOCKWISE, "Fichiers récents");
    if cx.settings.recent_files.is_empty() {
        theme::card(ui, |ui| {
            ui.label(RichText::new("Aucun fichier récent.").color(color::TEXT_DIM));
        });
        return;
    }
    let recent = cx.settings.recent_files.clone();
    for path in recent {
        let exists = path.exists();
        let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
        let frame = egui::Frame::new()
            .fill(color::CARD)
            .stroke(egui::Stroke::new(1.0, color::BORDER))
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(14, 10));
        let resp = frame
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(theme::icon(icons::CUBE, 22.0).color(if exists {
                        color::ACCENT
                    } else {
                        color::TEXT_FAINT
                    }));
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&name).strong());
                        ui.label(RichText::new(&dir).color(color::TEXT_FAINT).size(12.0));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button(icons::X).on_hover_text("Retirer de la liste").clicked() {
                            cx.push(Action::ForgetRecent(path.clone()));
                        }
                        if !exists {
                            ui.label(RichText::new("introuvable").color(color::WARNING).size(12.0));
                        }
                    });
                });
            })
            .response
            .interact(Sense::click());
        if exists && resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if exists && resp.clicked() {
            cx.push(Action::Open(path.clone()));
        }
        ui.add_space(6.0);
    }
}

fn features(ui: &mut egui::Ui) {
    theme::section_title(ui, icons::LIGHTNING, "Étapes, dans l'ordre du rail");
    let steps: [(&str, &str, &str); 6] = [
        (
            Page::Inspect.icon(),
            "1. Inspecter",
            "La construction en 3D avec les vraies textures, les blocs utilisés par type. Clic molette sur un bloc : n'afficher que ce type.",
        ),
        (
            Page::Prune.icon(),
            "2. Nettoyer",
            "Retirer ce que personne ne verra (terrain enfoui, grottes sombres), tout ce qui est sous ou au-dessus d'une hauteur, ou des types entiers (toute l'eau…).",
        ),
        (
            Page::Replace.icon(),
            "3. Remplacer",
            "Moins de types de blocs à farmer : variantes, familles, blocs rares, en gardant formes et orientations.",
        ),
        (
            Page::Progress.icon(),
            "4. Avancement",
            "Comparer avec une capture de ta survie et ne garder que ce qu'il reste à construire.",
        ),
        (
            Page::Split.icon(),
            "5. Découper",
            "Des régions qui tiennent dans tes shulkers, accessibles à pied, dans l'ordre de construction, avec leurs matériaux.",
        ),
        (
            icons::FLOPPY_DISK,
            "6. Exporter",
            "Chaque modification s'annule (Ctrl+Z) ; exporte la schematic modifiée (Ctrl+S) ou les régions du découpage.",
        ),
    ];
    for row in steps.chunks(2) {
        ui.columns(2, |cols| {
            for (col, &(glyph, title, text)) in cols.iter_mut().zip(row) {
                feature(col, glyph, title, text);
            }
        });
        ui.add_space(8.0);
    }
}

fn feature(ui: &mut egui::Ui, glyph: &str, title: &str, text: &str) {
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(theme::icon(glyph, 20.0).color(color::ACCENT));
            ui.label(RichText::new(title).strong().size(15.5));
        });
        ui.label(RichText::new(text).color(color::TEXT_DIM));
        ui.allocate_space(Vec2::new(0.0, 2.0));
    });
}
