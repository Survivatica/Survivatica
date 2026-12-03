//! Inspector: what the schematic contains and what is under the cursor. The
//! block list takes the height of the panel: click a type to show only it
//! (several possible), delete a type in one click (undoable).

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{self, Align, Layout, RichText, Sense};
use litestudio_schematic::Structure;

use super::{Action, PageContext, short_id as short};
use crate::document::{DocView, minecraft_version};
use crate::icons;
use crate::resources::IconKey;
use crate::theme::{self, color, format_bytes, format_count};

#[derive(Default)]
pub struct InspectTool {
    palette_filter: String,
}

/// One block type of the view: every state of one block id.
struct BlockType {
    id: String,
    /// A state to draw its icon and colour.
    sample: u32,
    count: u64,
}

fn block_types(view: &DocView) -> Vec<BlockType> {
    let s = &view.structure;
    let mut by_id: HashMap<&str, usize> = HashMap::new();
    let mut out: Vec<BlockType> = Vec::new();
    for &(st, n) in view.block_counts.iter() {
        let id = s.palette[st as usize].id();
        match by_id.get(id) {
            Some(&i) => out[i].count += n,
            None => {
                by_id.insert(id, out.len());
                out.push(BlockType { id: id.to_owned(), sample: st, count: n });
            }
        }
    }
    out.sort_by_key(|t| std::cmp::Reverse(t.count));
    out
}

/// `structure` without any block whose id is in `ids`.
pub fn without_types(structure: &Structure, ids: &[String]) -> (Structure, usize) {
    let drop: Vec<bool> = structure.palette.iter().map(|b| ids.iter().any(|id| b.id() == id)).collect();
    let mut out = structure.clone();
    let removed = out.retain_blocks(|i| !drop[structure.states[i] as usize]);
    (out, removed)
}

/// Push an undoable edit removing every block of these types.
pub fn delete_types(cx: &mut PageContext, structure: &Structure, ids: &[String]) {
    let (out, removed) = without_types(structure, ids);
    if removed == 0 {
        return;
    }
    let names: Vec<&str> = ids.iter().map(|id| short(id)).collect();
    let what = if names.len() <= 3 { names.join(", ") } else { format!("{} types de blocs", names.len()) };
    let label = format!("Supprimé : {what} ({} blocs)", format_count(removed as u64));
    cx.push(Action::Edit { label, structure: Arc::new(out) });
}

impl InspectTool {
    pub fn panel(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        let view = doc.shown();
        let s = &view.structure;
        let previewing = doc.preview.is_some();

        // Schematic, in two lines; the rest on demand.
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(doc.title()).strong().size(15.0));
                if !s.metadata.author.is_empty() {
                    ui.label(RichText::new(format!("par {}", s.metadata.author)).color(color::TEXT_DIM));
                }
            });
            let mut facts = Vec::new();
            if let Some(b) = s.bounds() {
                let d = b.size();
                facts.push(format!("{} × {} × {}", d.x, d.y, d.z));
            }
            facts.push(format!("{} blocs", format_count(s.block_count() as u64)));
            if let Some(v) = minecraft_version(s.data_version) {
                facts.push(format!("MC {v}"));
            }
            ui.label(RichText::new(facts.join("  ·  ")).color(color::TEXT_DIM).size(12.5));
            egui::CollapsingHeader::new(RichText::new("Détails").size(12.5).color(color::TEXT_DIM))
                .id_salt("inspect-details")
                .show(ui, |ui| {
                    theme::kv(ui, "États de blocs", format_count(s.palette.len() as u64 - 1));
                    theme::kv(ui, "Tile entities", format_count(s.tile_entities.len() as u64));
                    theme::kv(ui, "Entités", format_count(s.entities.len() as u64));
                    theme::kv(ui, "Data version", s.data_version.to_string());
                    if doc.regions.len() > 1 {
                        ui.add_space(4.0);
                        ui.label(RichText::new("Régions du fichier").color(color::TEXT_DIM).size(12.0));
                        for r in &doc.regions {
                            region_row(ui, cx, r);
                        }
                    }
                    ui.add_space(4.0);
                    ui.label(RichText::new("Performances").color(color::TEXT_DIM).size(12.0));
                    let (sc, fs) = (cx.viewport.scene_stats, cx.viewport.frame_stats);
                    theme::kv(ui, "Images / s", format!("{:.0}", cx.viewport.fps()));
                    theme::kv(ui, "Chunks visibles", format!("{} / {}", fs.visible_chunks, sc.chunks));
                    theme::kv(
                        ui,
                        "Faces dessinées",
                        format!("{} / {}", format_count(fs.drawn_quads), format_count(sc.quads)),
                    );
                    theme::kv(
                        ui,
                        "Mémoire GPU",
                        format!("{} / {}", format_bytes(sc.gpu_bytes_used), format_bytes(sc.gpu_bytes_reserved)),
                    );
                    theme::kv(ui, "Chargement", format!("{:.0?}", doc.load_time));
                });
        });

        // Hovered block: fixed height so the list below does not jump.
        ui.add_space(8.0);
        theme::card(ui, |ui| {
            ui.set_min_height(46.0);
            match cx.viewport.hover {
                Some(h) => {
                    let state = s.palette[h.state as usize].clone();
                    ui.horizontal(|ui| {
                        let icon = cx.resources.icons.get(&IconKey::Block(state.clone()));
                        theme::block_icon(ui, icon.as_ref(), view.palette.baked.get(h.state).color, 26.0);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(state.name()).strong());
                                ui.label(
                                    RichText::new(format!("{} {} {}", h.pos.x, h.pos.y, h.pos.z))
                                        .monospace()
                                        .color(color::TEXT_DIM)
                                        .size(12.0),
                                );
                            });
                            let props: Vec<String> = state.properties().map(|(k, v)| format!("{k}={v}")).collect();
                            if !props.is_empty() {
                                ui.label(
                                    RichText::new(props.join("  ")).monospace().color(color::TEXT_FAINT).size(11.5),
                                );
                            }
                        });
                    });
                    ui.label(
                        RichText::new("Clic molette ou I : n'afficher que ce type (ou le retirer)")
                            .color(color::TEXT_FAINT)
                            .size(11.5),
                    );
                }
                None => {
                    ui.label(
                        RichText::new(format!("{}  Survole un bloc dans la vue 3D", icons::CURSOR_CLICK))
                            .color(color::TEXT_DIM),
                    );
                    ui.label(
                        RichText::new("Clic molette ou I sur un bloc : n'afficher que ce type")
                            .color(color::TEXT_FAINT)
                            .size(11.5),
                    );
                }
            }
        });

        // Block types: the rest of the panel.
        ui.add_space(10.0);
        let types = block_types(view);
        let shown: Vec<&BlockType> = types.iter().filter(|t| cx.filters.shows_block_type(&t.id)).collect();
        ui.horizontal(|ui| {
            theme::section_title(ui, icons::LIST_BULLETS, &format!("Blocs utilisés · {} types", types.len()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .small_button(format!("{}  Copier", icons::EXPORT))
                    .on_hover_text("Copie la liste (bloc, nombre, stacks, %) : à coller dans un tableur ou un message")
                    .clicked()
                {
                    ui.ctx().copy_text(block_list_text(&types, s.block_count()));
                    cx.notify(crate::notifications::Level::Info, "Liste des blocs copiée");
                }
            });
        });
        if !shown.is_empty() {
            let ids: Vec<String> = shown.iter().map(|t| t.id.clone()).collect();
            let blocks: u64 = shown.iter().map(|t| t.count).sum();
            egui::Frame::new()
                .fill(color::ACCENT_DIM.gamma_multiply(0.35))
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} type{} affiché{} · {} blocs",
                                ids.len(),
                                if ids.len() > 1 { "s" } else { "" },
                                if ids.len() > 1 { "s" } else { "" },
                                format_count(blocks)
                            ))
                            .color(color::TEXT),
                        );
                        if ui.small_button(format!("{}  Tout afficher", icons::EYE)).clicked() {
                            for id in &ids {
                                cx.filters.toggle_block_type(id);
                            }
                        }
                        let delete = ui
                            .add_enabled(
                                !previewing && !cx.busy,
                                egui::Button::new(format!("{}  Supprimer", icons::TRASH)).small(),
                            )
                            .on_hover_text("Supprime tous ces blocs de la schematic (annulable avec Ctrl+Z)")
                            .on_disabled_hover_text("Ferme l'aperçu d'abord");
                        if delete.clicked() {
                            delete_types(cx, &doc.structure().clone(), &ids);
                            for id in &ids {
                                cx.filters.toggle_block_type(id);
                            }
                        }
                    });
                });
            ui.add_space(4.0);
        }
        ui.add(
            egui::TextEdit::singleline(&mut self.palette_filter)
                .id(crate::pages::search_id())
                .hint_text(format!("{}  Filtrer…", icons::MAGNIFYING_GLASS))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
        let needle = self.palette_filter.to_lowercase();
        let total = s.block_count().max(1) as f32;
        let mut toggle = None;
        let mut delete = None;
        egui::ScrollArea::vertical().id_salt("block-types").auto_shrink(false).show(ui, |ui| {
            for t in types.iter().filter(|t| needle.is_empty() || t.id.contains(&needle)) {
                let on = cx.filters.shows_block_type(&t.id);
                let state = s.palette[t.sample as usize].clone();
                let mut row_click = false;
                let row_left = ui.max_rect().left();
                ui.horizontal(|ui| {
                    ui.set_min_height(24.0);
                    // Icon and name: the click target, apart from the buttons.
                    let name_area = ui.available_width() - 150.0;
                    let target = ui.scope_builder(egui::UiBuilder::new().sense(Sense::click()), |ui| {
                        ui.set_min_width(name_area.max(80.0));
                        ui.horizontal(|ui| {
                            let icon = cx.resources.icons.get(&IconKey::Block(state.clone()));
                            theme::block_icon(ui, icon.as_ref(), view.palette.baked.get(t.sample).color, 20.0);
                            let name = RichText::new(short(&t.id)).size(13.0);
                            ui.label(if on { name.color(color::ACCENT).strong() } else { name });
                        });
                    });
                    row_click = target
                        .response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(if on {
                            "Ne plus l'afficher seul"
                        } else {
                            "N'afficher que ce type (plusieurs possibles)"
                        })
                        .clicked();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // The buttons show when the pointer is on this row (not elsewhere at its height).
                        let row = ui.max_rect().with_min_x(row_left);
                        let hovered = ui.rect_contains_pointer(row);
                        if hovered || on {
                            let trash = ui
                                .add_enabled(
                                    !previewing && !cx.busy,
                                    egui::Button::new(theme::icon(icons::TRASH, 13.0).color(color::ERROR))
                                        .small()
                                        .frame(false),
                                )
                                .on_hover_text(format!(
                                    "Supprimer les {} blocs {} (annulable)",
                                    format_count(t.count),
                                    short(&t.id)
                                ))
                                .on_disabled_hover_text("Ferme l'aperçu d'abord");
                            if trash.clicked() {
                                delete = Some(t.id.clone());
                            }
                            let eye = ui
                                .add(
                                    egui::Button::new(theme::icon(icons::EYE, 13.0).color(if on {
                                        color::ACCENT
                                    } else {
                                        color::TEXT_DIM
                                    }))
                                    .small()
                                    .frame(false),
                                )
                                .on_hover_text(if on {
                                    "Ne plus l'afficher seul"
                                } else {
                                    "N'afficher que ce type (plusieurs possibles)"
                                });
                            if eye.clicked() {
                                toggle = Some(t.id.clone());
                            }
                        }
                        let share = t.count as f32 / total * 100.0;
                        ui.label(RichText::new(percent(share)).color(color::TEXT_FAINT).size(11.5));
                        ui.label(
                            RichText::new(format!("{} st.", format_count(stacks(&t.id, t.count))))
                                .color(color::TEXT_FAINT)
                                .size(11.5),
                        )
                        .on_hover_text("Stacks à farmer");
                        ui.label(RichText::new(format_count(t.count)).color(color::TEXT_DIM).size(12.5))
                            .on_hover_text(format!("{share:.1} % des blocs"));
                    });
                });
                if row_click {
                    toggle = Some(t.id.clone());
                }
            }
        });
        if let Some(id) = toggle {
            cx.filters.toggle_block_type(&id);
        }
        if let Some(id) = delete {
            cx.filters.remove_block_type(&id);
            delete_types(cx, &doc.structure().clone(), &[id]);
        }
    }
}

/// Stacks of `count` blocks of `id` (64, 16 or 1 per stack).
fn stacks(id: &str, count: u64) -> u64 {
    count.div_ceil(u64::from(litestudio_materials::StackSizes::embedded().get_max_stack_size(id).max(1)))
}

/// "17 %", "0.4 %", "< 0.1 %".
fn percent(share: f32) -> String {
    match share {
        s if s >= 10.0 => format!("{s:.0} %"),
        s if s >= 0.1 => format!("{s:.1} %"),
        _ => "< 0.1 %".to_owned(),
    }
}

/// Tab-separated list of the block types, for a spreadsheet or a message.
fn block_list_text(types: &[BlockType], total: usize) -> String {
    let mut out = String::from("bloc\tnombre\tstacks\t%\n");
    for t in types {
        let share = t.count as f64 / total.max(1) as f64 * 100.0;
        out.push_str(&format!("{}\t{}\t{}\t{share:.2}\n", short(&t.id), t.count, stacks(&t.id, t.count)));
    }
    out
}

fn region_row(ui: &mut egui::Ui, cx: &mut PageContext, r: &crate::document::SourceRegion) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(&r.name).strong());
        let d = r.bounds.size();
        ui.label(
            RichText::new(format!("{}×{}×{} · {} blocs", d.x, d.y, d.z, format_count(r.blocks as u64)))
                .color(color::TEXT_DIM)
                .size(12.0),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let label = format!("Région {}", r.name);
            let on = cx.filters.regions.iter().any(|(l, _)| *l == label);
            let tip = if on { "Ne plus isoler cette région" } else { "Isoler cette région (plusieurs possibles)" };
            let glyph = theme::icon(icons::EYE, 14.0).color(if on { color::ACCENT } else { color::TEXT });
            if ui.add(egui::Button::new(glyph).small()).on_hover_text(tip).clicked() {
                cx.filters.toggle_region(&label, Arc::from(vec![r.bounds]));
                if !on {
                    cx.viewport.frame_box(r.bounds);
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_list_is_tab_separated_with_stacks() {
        let types = vec![
            BlockType { id: "minecraft:stone".into(), sample: 1, count: 130 },
            BlockType { id: "minecraft:oak_sign".into(), sample: 2, count: 20 },
        ];
        let text = block_list_text(&types, 150);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "bloc\tnombre\tstacks\t%");
        assert_eq!(lines[1], "stone\t130\t3\t86.67");
        assert_eq!(lines[2], "oak_sign\t20\t2\t13.33", "signs stack by 16");
        assert_eq!(percent(42.4), "42 %");
        assert_eq!(percent(0.05), "< 0.1 %");
    }
}
