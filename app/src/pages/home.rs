//! Welcome page: open a file, recent files, what the app can do.

use eframe::egui::{self, Align, Layout, RichText, Sense, Vec2};

use super::{Action, Page, PageContext};
use crate::icons;
use crate::theme::{self, color, format_count};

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
                RichText::new("View and prepare your Litematica schematics for survival")
                    .size(16.0)
                    .color(color::TEXT_DIM),
            );
            ui.label(RichText::new(format!("version {}", crate::update::CURRENT)).size(12.0).color(color::TEXT_FAINT));
            ui.add_space(20.0);
            if theme::primary_button(ui, format!("{}  Open a .litematic file", icons::FOLDER_OPEN)).clicked() {
                cx.push(Action::OpenDialog);
            }
            ui.add_space(6.0);
            ui.label(RichText::new("or drag and drop a file into the window").color(color::TEXT_FAINT).size(12.5));
        });

        ui.add_space(36.0);
        ui.vertical_centered(|ui| {
            ui.set_max_width(width);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                textures(ui, cx);
                ui.add_space(20.0);
                saved_works(ui, cx);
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
    theme::section_title(ui, icons::IMAGES, "Minecraft textures");
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            let (glyph, c, text) = match &cx.resources.status {
                _ if cx.settings.flat_colours => {
                    (icons::PALETTE, color::TEXT_DIM, "Flat colors (chosen in Settings)".to_owned())
                }
                Status::Ready => (icons::CHECK_CIRCLE, color::ACCENT, format!("Ready: {}", cx.resources.describe())),
                Status::Loading => (icons::ARROWS_CLOCKWISE, color::INFO, "Loading…".to_owned()),
                Status::Failed(e) => (icons::WARNING, color::ERROR, e.clone()),
                Status::Flat => (
                    icons::WARNING,
                    color::WARNING,
                    "No Minecraft installation found: rendering in flat colors.".to_owned(),
                ),
            };
            ui.label(theme::icon(glyph, 18.0).color(c));
            ui.label(RichText::new(text).color(c));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(format!("{}  Configure", icons::GEAR)).clicked() {
                    cx.push(Action::OpenSettings(Some(crate::pages::SettingsSection::Textures)));
                }
            });
        });
    });
}

/// Works saved in the data folder, most recent first.
fn saved_works(ui: &mut egui::Ui, cx: &mut PageContext) {
    if cx.library.works.is_empty() {
        return;
    }
    theme::section_title(ui, icons::FOLDER, "Saved works");
    for w in &cx.library.works {
        let open = cx.doc.and_then(|d| d.work.as_ref()).is_some_and(|l| l.id == w.id);
        let resp = row_frame()
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(theme::icon(icons::FOLDER, 22.0).color(color::INFO));
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&w.name).strong());
                            if open {
                                theme::badge(ui, "open", color::ACCENT);
                            }
                        });
                        let edits = match w.head {
                            0 => "no edits".to_owned(),
                            1 => "1 edit".to_owned(),
                            n => format!("{n} edits"),
                        };
                        let delta = w.blocks as i64 - w.base_blocks as i64;
                        let change = if delta == 0 {
                            String::new()
                        } else {
                            format!(" ({}{})", if delta < 0 { "−" } else { "+" }, format_count(delta.unsigned_abs()))
                        };
                        ui.label(
                            RichText::new(format!(
                                "{edits} · {} blocks{change} · saved {}",
                                format_count(w.blocks),
                                crate::timefmt::ago(w.saved_at)
                            ))
                            .color(color::TEXT_FAINT)
                            .size(12.0),
                        )
                        .on_hover_text(format!(
                            "From {}\nSaved {}",
                            w.source_path.display(),
                            crate::timefmt::date_time(w.saved_at)
                        ));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.menu_button(theme::icon(icons::DOTS_THREE, 16.0), |ui| {
                            ui.label(RichText::new("Delete this work and its history?").color(color::TEXT_DIM));
                            let delete = egui::Button::new(
                                RichText::new(format!("{}  Delete permanently", icons::TRASH)).color(color::ERROR),
                            );
                            if ui.add_enabled(!open, delete).on_disabled_hover_text("Close it first").clicked() {
                                cx.actions.push(Action::DeleteWork(w.id.clone()));
                                ui.close();
                            }
                        });
                    });
                });
            })
            .response
            .interact(Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() && !open {
            cx.actions.push(Action::OpenWork(w.id.clone()));
        }
        ui.add_space(6.0);
    }
    ui.add_space(14.0);
}

fn row_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(color::CARD)
        .stroke(egui::Stroke::new(1.0, color::BORDER))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(14, 10))
}

fn recent_files(ui: &mut egui::Ui, cx: &mut PageContext) {
    theme::section_title(ui, icons::CLOCK_COUNTER_CLOCKWISE, "Recent files");
    if cx.settings.recent_files.is_empty() {
        theme::card(ui, |ui| {
            ui.label(RichText::new("No recent files.").color(color::TEXT_DIM));
        });
        return;
    }
    let recent = cx.settings.recent_files.clone();
    for path in recent {
        let exists = path.exists();
        let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
        let resp = row_frame()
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
                        if ui.small_button(icons::X).on_hover_text("Remove from the list").clicked() {
                            cx.push(Action::ForgetRecent(path.clone()));
                        }
                        if !exists {
                            ui.label(RichText::new("not found").color(color::WARNING).size(12.0));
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
    theme::section_title(ui, icons::LIGHTNING, "Steps, in the order of the rail");
    let steps: [(&str, &str, &str); 6] = [
        (
            Page::Inspect.icon(),
            "1. Inspect",
            "The build in 3D with the real textures, and the blocks used by type. Middle click a block to show only that type.",
        ),
        (
            Page::Prune.icon(),
            "2. Clean up",
            "Remove what nobody will see (buried terrain, dark caves), everything below or above a height, or whole types (all the water…).",
        ),
        (
            Page::Replace.icon(),
            "3. Replace",
            "Fewer block types to farm: variants, families, rare blocks, keeping shapes and orientations.",
        ),
        (
            Page::Progress.icon(),
            "4. Progress",
            "Compare with a capture of your survival world and keep only what's left to build.",
        ),
        (
            Page::Split.icon(),
            "5. Split",
            "Regions that fit in your shulkers, walkable, in build order, with their materials.",
        ),
        (
            icons::FLOPPY_DISK,
            "6. Save & export",
            "Every change can be undone (Ctrl+Z). Save your work with its history (Ctrl+S), export the schematic (Ctrl+E) or the split regions.",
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
