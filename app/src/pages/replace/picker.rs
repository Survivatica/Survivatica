//! Modal to pick blocks to replace and what replaces them.

use std::collections::BTreeSet;

use eframe::egui::{self, Align, Layout, RichText, Sense, Stroke};
use litestudio_materials::BlockCatalog;
use litestudio_substitute::{AIR, Config, Override, Plan, suggestions};

use super::{ColorTable, Event, block_icon, short};
use crate::icons;
use crate::pages::PageContext;
use crate::theme::{self, color, format_count};

pub struct Picker {
    /// Sources given by the caller (editing rows): not editable.
    fixed: bool,
    sources: BTreeSet<String>,
    target: Option<String>,
    source_search: String,
    target_search: String,
}

/// A selectable line with a block.
fn block_line(
    ui: &mut egui::Ui,
    cx: &mut PageContext,
    colors: &ColorTable,
    id: &str,
    selected: bool,
    extra: impl FnOnce(&mut egui::Ui),
) -> bool {
    let r = egui::Frame::new()
        .fill(if selected { color::ACCENT_DIM.gamma_multiply(0.55) } else { egui::Color32::TRANSPARENT })
        .stroke(if selected { Stroke::new(1.0, color::ACCENT) } else { Stroke::NONE })
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                block_icon(ui, cx, colors, id, 20.0);
                let name = if id == AIR { "Rien (supprimer les blocs)" } else { short(id) };
                ui.label(RichText::new(name).color(if selected { color::TEXT_STRONG } else { color::TEXT }));
                ui.with_layout(Layout::right_to_left(Align::Center), extra);
            });
        })
        .response
        .interact(Sense::click());
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl Picker {
    pub fn new(sources: Vec<String>) -> Self {
        Self {
            fixed: !sources.is_empty(),
            sources: sources.into_iter().collect(),
            target: None,
            source_search: String::new(),
            target_search: String::new(),
        }
    }

    /// `None` while open; `Some(None)` when cancelled; `Some(Some(event))` when confirmed.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        cx: &mut PageContext,
        colors: &ColorTable,
        inventory: &[(String, u64)],
        plan: &Plan,
        config: &Config,
    ) -> Option<Option<Event>> {
        let mut result = None;
        let modal = egui::Modal::new(egui::Id::unique("replace-picker")).show(ctx, |ui| {
            ui.set_width(780.0);
            let title = match (self.fixed, self.sources.iter().next()) {
                (true, Some(s)) if self.sources.len() == 1 => format!("Remplacer {}", short(s)),
                (true, _) => format!("Remplacer {} types de blocs", self.sources.len()),
                _ => "Nouveau remplacement".to_owned(),
            };
            ui.horizontal(|ui| {
                ui.label(theme::icon(icons::SWAP, 20.0).color(color::ACCENT));
                ui.label(RichText::new(title).size(17.0).strong().color(color::TEXT_STRONG));
            });
            ui.label(
                RichText::new("L'orientation, les propriétés compatibles et les données des blocs sont conservées.")
                    .color(color::TEXT_DIM)
                    .size(12.5),
            );
            ui.add_space(8.0);

            ui.columns(if self.fixed { 1 } else { 2 }, |cols| {
                if !self.fixed {
                    let ui = &mut cols[0];
                    ui.label(RichText::new("1. Blocs à remplacer").strong());
                    ui.add(
                        egui::TextEdit::singleline(&mut self.source_search)
                            .hint_text(format!("{}  Chercher dans la schematic…", icons::MAGNIFYING_GLASS))
                            .desired_width(f32::INFINITY),
                    );
                    let needle = self.source_search.to_lowercase();
                    egui::ScrollArea::vertical().id_salt("picker-sources").max_height(380.0).auto_shrink(false).show(
                        ui,
                        |ui| {
                            for (id, n) in inventory.iter().filter(|(id, _)| needle.is_empty() || id.contains(&needle))
                            {
                                let selected = self.sources.contains(id);
                                if block_line(ui, cx, colors, id, selected, |ui| {
                                    ui.label(RichText::new(format_count(*n)).size(12.0).color(color::TEXT_DIM));
                                }) {
                                    if selected {
                                        self.sources.remove(id);
                                    } else {
                                        self.sources.insert(id.clone());
                                    }
                                }
                            }
                        },
                    );
                }
                let ui = cols.last_mut().expect("at least one column");
                ui.label(RichText::new(if self.fixed { "Remplacer par" } else { "2. Remplacer par" }).strong());
                ui.add(
                    egui::TextEdit::singleline(&mut self.target_search)
                        .hint_text(format!("{}  Chercher un bloc Minecraft…", icons::MAGNIFYING_GLASS))
                        .desired_width(f32::INFINITY),
                );
                let needle = self.target_search.to_lowercase();
                egui::ScrollArea::vertical().id_salt("picker-targets").max_height(380.0).auto_shrink(false).show(
                    ui,
                    |ui| {
                        // Similar blocks already in the final list, for the most used source.
                        let first =
                            inventory.iter().find(|(id, _)| self.sources.contains(id)).map(|(id, _)| id.clone());
                        if let Some(src) = first {
                            let pool: Vec<String> = plan.result().into_iter().map(|(id, ..)| id).collect();
                            let rgb = |id: &str| colors.rgb(id);
                            let sugg: Vec<_> = suggestions(&src, pool.iter().map(String::as_str), &rgb)
                                .into_iter()
                                .filter(|(id, _)| needle.is_empty() || id.contains(&needle))
                                .take(8)
                                .collect();
                            if !sugg.is_empty() {
                                ui.label(
                                    RichText::new(format!("Ressemblants, déjà dans la liste ({})", short(&src)))
                                        .size(12.0)
                                        .color(color::TEXT_DIM),
                                );
                                for (id, s) in sugg {
                                    let selected = self.target.as_deref() == Some(id.as_str());
                                    if block_line(ui, cx, colors, &id, selected, |ui| {
                                        theme::badge(ui, format!("{:.0} %", s * 100.0), theme::similarity_color(s));
                                    }) {
                                        self.target = Some(id);
                                    }
                                }
                                ui.add_space(6.0);
                            }
                        }
                        if needle.is_empty() || "rien supprimer air".contains(&needle) {
                            let selected = self.target.as_deref() == Some(AIR);
                            if block_line(ui, cx, colors, AIR, selected, |_| {}) {
                                self.target = Some(AIR.to_owned());
                            }
                            ui.add_space(6.0);
                        }
                        ui.label(RichText::new("Tous les blocs").size(12.0).color(color::TEXT_DIM));
                        for b in BlockCatalog::embedded()
                            .blocks()
                            .iter()
                            .filter(|b| !b.name.ends_with("air") && (needle.is_empty() || b.name.contains(&needle)))
                            .take(200)
                        {
                            let id = b.id();
                            let selected = self.target.as_deref() == Some(id.as_str());
                            if block_line(ui, cx, colors, &id, selected, |_| {}) {
                                self.target = Some(id);
                            }
                        }
                    },
                );
            });

            ui.add_space(10.0);
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Annuler").clicked() {
                    result = Some(None);
                }
                if self.fixed
                    && self.sources.len() == 1
                    && let Some(s) = self.sources.iter().next()
                    && config.overrides.contains_key(s)
                    && ui.button(format!("{}  Revenir au choix automatique", icons::ARROW_COUNTER_CLOCKWISE)).clicked()
                {
                    result = Some(Some(Event::ClearOverride(s.clone())));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let sources: Vec<String> =
                        self.sources.iter().filter(|s| Some(*s) != self.target.as_ref()).cloned().collect();
                    let ready = !sources.is_empty() && self.target.is_some();
                    let label = match &self.target {
                        Some(t) if t == AIR => format!("{}  Supprimer", icons::TRASH),
                        Some(t) => format!("{}  Remplacer par {}", icons::CHECK, short(t)),
                        None => "Choisis un bloc".to_owned(),
                    };
                    ui.add_enabled_ui(ready, |ui| {
                        if theme::primary_button(ui, label).clicked()
                            && let Some(t) = &self.target
                        {
                            result = Some(Some(Event::SetOverride(sources.clone(), Override::Replace(t.clone()))));
                        }
                    });
                    if !self.fixed {
                        ui.label(
                            RichText::new(format!(
                                "{} sélectionné{}",
                                sources.len(),
                                if sources.len() > 1 { "s" } else { "" }
                            ))
                            .color(color::TEXT_DIM),
                        );
                    }
                });
            });
        });
        if modal.should_close() && result.is_none() {
            result = Some(None);
        }
        result
    }
}
