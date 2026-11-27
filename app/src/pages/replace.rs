//! Replace block types (or delete them), with undo.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use eframe::egui::{self, Align, Layout, RichText, Sense};
use litestudio_materials::BlockCatalog;
use litestudio_schematic::BlockState;

use super::{Action, PageContext};
use crate::icons;
use crate::resources::IconKey;
use crate::theme::{self, color, format_count};

const AIR: &str = "minecraft:air";

pub struct ReplaceTool {
    source_search: String,
    /// Block ids to replace (all their states).
    selected: BTreeSet<String>,
    target: Option<String>,
    target_search: String,
    keep_properties: bool,
    isolate: bool,
}

impl Default for ReplaceTool {
    fn default() -> Self {
        Self {
            source_search: String::new(),
            selected: BTreeSet::new(),
            target: None,
            target_search: String::new(),
            keep_properties: true,
            isolate: false,
        }
    }
}

/// Blocks of the document grouped by id: (id, count, a representative palette index).
fn block_types(view: &crate::document::DocView) -> Vec<(String, u64, u32)> {
    let mut by_id: BTreeMap<String, (u64, u32)> = BTreeMap::new();
    for &(st, n) in view.block_counts.iter() {
        let e = by_id.entry(view.structure.palette[st as usize].id().to_owned()).or_insert((0, st));
        e.0 += n;
    }
    let mut v: Vec<_> = by_id.into_iter().map(|(id, (n, st))| (id, n, st)).collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.1));
    v
}

fn short(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

impl ReplaceTool {
    pub fn panel(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        if doc.preview.is_some() {
            ui.label(
                RichText::new("Un aperçu est affiché : ferme-le pour modifier la schematic.").color(color::WARNING),
            );
            if ui.button(format!("{}  Fermer l'aperçu", icons::X)).clicked() {
                cx.push(Action::Preview(None));
            }
            return;
        }
        let view = &doc.view;
        let types = block_types(view);
        self.selected.retain(|id| types.iter().any(|t| &t.0 == id));
        let affected: u64 = types.iter().filter(|t| self.selected.contains(&t.0)).map(|t| t.1).sum();

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // 1. Sources
            theme::section_title(ui, icons::SELECTION_ALL, "1. Blocs à remplacer");
            theme::card(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.source_search)
                        .hint_text(format!("{}  Chercher dans la schematic…", icons::MAGNIFYING_GLASS))
                        .desired_width(f32::INFINITY),
                );
                let needle = self.source_search.to_lowercase();
                egui::ScrollArea::vertical().id_salt("sources").max_height(240.0).show(ui, |ui| {
                    for (id, n, st) in types.iter().filter(|t| needle.is_empty() || t.0.contains(&needle)) {
                        let mut checked = self.selected.contains(id);
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut checked, "").changed() {
                                if checked {
                                    self.selected.insert(id.clone());
                                } else {
                                    self.selected.remove(id);
                                }
                            }
                            let icon = cx.resources.icons.get(&IconKey::Item(id.clone()));
                            theme::block_icon(ui, icon.as_ref(), view.palette.baked.get(*st).color, 20.0);
                            ui.label(short(id));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(format_count(*n)).color(color::TEXT_DIM).size(12.5));
                            });
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} types · {} blocs", self.selected.len(), format_count(affected)))
                            .color(color::TEXT_DIM),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(!self.selected.is_empty(), egui::Button::new("Tout désélectionner").small())
                            .clicked()
                        {
                            self.selected.clear();
                        }
                    });
                });
                ui.checkbox(&mut self.isolate, "Ne montrer que ces blocs dans la vue");
            });
            self.update_filter(cx, view);

            // 2. Target
            ui.add_space(10.0);
            theme::section_title(ui, icons::ARROW_RIGHT, "2. Remplacer par");
            theme::card(ui, |ui| {
                if let Some(t) = &self.target {
                    ui.horizontal(|ui| {
                        if t == AIR {
                            ui.label(theme::icon(icons::TRASH, 20.0).color(color::WARNING));
                            ui.label(RichText::new("Rien (supprimer les blocs)").strong());
                        } else {
                            let icon = cx.resources.icons.get(&IconKey::Item(t.clone()));
                            theme::block_icon(ui, icon.as_ref(), [128; 3], 24.0);
                            ui.label(RichText::new(short(t)).strong());
                        }
                    });
                    ui.separator();
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.target_search)
                        .hint_text(format!("{}  Chercher un bloc Minecraft…", icons::MAGNIFYING_GLASS))
                        .desired_width(f32::INFINITY),
                );
                let needle = self.target_search.to_lowercase();
                egui::ScrollArea::vertical().id_salt("targets").max_height(220.0).show(ui, |ui| {
                    let mut pick = |ui: &mut egui::Ui, id: String, label: &str, glyph: Option<&str>| {
                        let selected = self.target.as_deref() == Some(id.as_str());
                        let r = ui
                            .horizontal(|ui| {
                                match glyph {
                                    Some(g) => {
                                        ui.label(theme::icon(g, 18.0).color(color::WARNING));
                                    }
                                    None => {
                                        let icon = cx.resources.icons.get(&IconKey::Item(id.clone()));
                                        theme::block_icon(ui, icon.as_ref(), [128; 3], 20.0);
                                    }
                                }
                                let t = RichText::new(label);
                                ui.label(if selected { t.color(color::ACCENT) } else { t });
                                ui.allocate_space(egui::vec2(ui.available_width(), 0.0));
                            })
                            .response
                            .interact(Sense::click());
                        if r.clicked() {
                            self.target = Some(id);
                        }
                    };
                    if needle.is_empty() || "air supprimer".contains(&needle) {
                        pick(ui, AIR.to_owned(), "Rien (supprimer)", Some(icons::TRASH));
                    }
                    for b in BlockCatalog::embedded()
                        .blocks()
                        .iter()
                        .filter(|b| b.name != "air" && (needle.is_empty() || b.name.contains(&needle)))
                        .take(150)
                    {
                        pick(ui, b.id(), &b.name, None);
                    }
                });
                ui.checkbox(&mut self.keep_properties, "Conserver l'orientation et les propriétés compatibles")
                    .on_hover_text(
                        "Ex. : un escalier en chêne tourné vers l'est devient un escalier en épicéa tourné vers l'est.",
                    );
            });

            // 3. Apply
            ui.add_space(12.0);
            let ready = !self.selected.is_empty() && self.target.is_some() && !cx.busy;
            ui.add_enabled_ui(ready, |ui| {
                let label = match &self.target {
                    Some(t) if t == AIR => format!("{}  Supprimer {} blocs", icons::TRASH, format_count(affected)),
                    _ => format!("{}  Remplacer {} blocs", icons::SWAP, format_count(affected)),
                };
                if theme::primary_button(ui, label).clicked() {
                    self.apply(cx, view);
                }
            });
            ui.label(
                RichText::new("Annulable avec Ctrl+Z. Exporte ensuite avec Ctrl+S ou depuis le Découpage.")
                    .color(color::TEXT_FAINT)
                    .size(12.0),
            );

            // History
            let history: Vec<&str> = doc.history().collect();
            if !history.is_empty() {
                ui.add_space(12.0);
                theme::section_title(ui, icons::CLOCK_COUNTER_CLOCKWISE, "Historique");
                theme::card(ui, |ui| {
                    for (i, label) in history.iter().enumerate().rev() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{}.", i + 1)).color(color::TEXT_FAINT));
                            ui.label(*label);
                        });
                    }
                    if ui.button(format!("{}  Annuler la dernière modification", icons::ARROW_U_UP_LEFT)).clicked() {
                        cx.push(Action::Undo);
                    }
                });
            }
        });
    }

    fn update_filter(&self, cx: &mut PageContext, view: &crate::document::DocView) {
        const LABEL: &str = "Blocs à remplacer";
        let is_ours = cx.filters.blocks.as_ref().is_some_and(|(l, _)| l == LABEL);
        if self.isolate && !self.selected.is_empty() {
            let mask: Vec<bool> = view.structure.palette.iter().map(|b| self.selected.contains(b.id())).collect();
            if cx.filters.blocks.as_ref().is_none_or(|(_, m)| **m != *mask) {
                cx.filters.blocks = Some((LABEL.to_owned(), Arc::from(mask)));
            }
        } else if is_ours {
            cx.filters.blocks = None;
        }
    }

    fn apply(&mut self, cx: &mut PageContext, view: &crate::document::DocView) {
        let Some(target) = self.target.clone() else { return };
        let catalog = BlockCatalog::embedded();
        let mut structure = (*view.structure).clone();
        let keep = self.keep_properties;
        let selected = &self.selected;
        let report = structure.map_states(|s| {
            selected.contains(s.id()).then(|| {
                if target == AIR {
                    BlockState::air()
                } else if keep {
                    catalog.convert(s, &target)
                } else {
                    catalog.get(&target).map_or_else(|| BlockState::simple(&target), |d| d.default_state())
                }
            })
        });
        let names: Vec<&str> = self.selected.iter().map(|s| short(s)).collect();
        let what = if names.len() > 2 { format!("{} types de blocs", names.len()) } else { names.join(", ") };
        let label = if target == AIR {
            format!("Supprimé {} ({} blocs)", what, format_count(report.removed as u64))
        } else {
            format!("Remplacé {} par {} ({} blocs)", what, short(&target), format_count(report.changed as u64))
        };
        cx.push(Action::Edit { label, structure: Arc::new(structure) });
        self.selected.clear();
    }
}
