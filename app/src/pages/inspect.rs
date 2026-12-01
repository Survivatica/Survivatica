//! Inspector: what the schematic contains, what is under the cursor, render
//! settings and performance.

use std::sync::Arc;

use eframe::egui::{self, Align, Layout, RichText, Sense};

use super::PageContext;
use crate::document::minecraft_version;
use crate::icons;
use crate::resources::IconKey;
use crate::theme::{self, color, format_bytes, format_count};

#[derive(Default)]
pub struct InspectTool {
    palette_filter: String,
}

impl InspectTool {
    pub fn panel(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let view = doc.shown();
            let s = &view.structure;
            theme::section_title(ui, icons::INFO, "Schematic");
            theme::card(ui, |ui| {
                ui.label(RichText::new(doc.title()).strong().size(16.0));
                if !s.metadata.author.is_empty() {
                    ui.label(RichText::new(format!("par {}", s.metadata.author)).color(color::TEXT_DIM));
                }
                ui.add_space(4.0);
                if let Some(b) = s.bounds() {
                    let d = b.size();
                    theme::kv(ui, "Dimensions", format!("{} × {} × {}", d.x, d.y, d.z));
                }
                theme::kv(ui, "Blocs", format_count(s.block_count() as u64));
                theme::kv(ui, "États de blocs", format_count(s.palette.len() as u64 - 1));
                theme::kv(ui, "Régions", doc.regions.len().to_string());
                theme::kv(ui, "Tile entities", format_count(s.tile_entities.len() as u64));
                theme::kv(ui, "Entités", format_count(s.entities.len() as u64));
                let mc = minecraft_version(s.data_version).map_or_else(|| "inconnue".to_owned(), |v| format!("≈ {v}"));
                theme::kv(ui, "Version Minecraft", format!("{mc}  (data {})", s.data_version));
            });

            ui.add_space(10.0);
            theme::section_title(ui, icons::SLIDERS_HORIZONTAL, "Rendu");
            theme::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Occlusion ambiante");
                    ui.add(egui::Slider::new(&mut cx.settings.ambient_occlusion, 0.0..=1.0).show_value(false));
                });
                cx.viewport.settings.ambient_occlusion = cx.settings.ambient_occlusion;
                ui.checkbox(&mut cx.settings.fog, "Brouillard de distance");
                let diagonal = view.world.bounds().map_or(64.0, |b| b.size().as_vec3().length());
                cx.viewport.settings.fog_density =
                    if cx.settings.fog { litestudio_render::RenderSettings::fog_for_size(diagonal) } else { 0.0 };
            });

            if doc.regions.len() > 1 {
                ui.add_space(10.0);
                theme::section_title(ui, icons::STACK, "Régions du fichier");
                theme::card(ui, |ui| {
                    for r in &doc.regions {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&r.name).strong());
                            let d = r.bounds.size();
                            ui.label(
                                RichText::new(format!(
                                    "{}×{}×{} · {} blocs",
                                    d.x,
                                    d.y,
                                    d.z,
                                    format_count(r.blocks as u64)
                                ))
                                .color(color::TEXT_DIM)
                                .size(12.5),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let label = format!("Région {}", r.name);
                                let on = cx.filters.regions.iter().any(|(l, _)| *l == label);
                                let tip = if on {
                                    "Ne plus isoler cette région"
                                } else {
                                    "Isoler cette région (plusieurs possibles)"
                                };
                                if ui
                                    .add(
                                        egui::Button::new(theme::icon(icons::EYE, 14.0).color(if on {
                                            color::ACCENT
                                        } else {
                                            color::TEXT
                                        }))
                                        .small(),
                                    )
                                    .on_hover_text(tip)
                                    .clicked()
                                {
                                    cx.filters.toggle_region(&label, Arc::from(vec![r.bounds]));
                                    if !on {
                                        cx.viewport.frame_box(r.bounds);
                                    }
                                }
                            });
                        });
                    }
                });
            }

            ui.add_space(10.0);
            theme::section_title(ui, icons::CURSOR_CLICK, "Bloc survolé");
            theme::card(ui, |ui| match cx.viewport.hover {
                Some(h) => {
                    let state = s.palette[h.state as usize].clone();
                    ui.horizontal(|ui| {
                        let icon = cx.resources.icons.get(&IconKey::Block(state.clone()));
                        theme::block_icon(ui, icon.as_ref(), view.palette.baked.get(h.state).color, 28.0);
                        ui.label(RichText::new(state.name()).strong().monospace());
                    });
                    theme::kv(ui, "Position", format!("{} {} {}", h.pos.x, h.pos.y, h.pos.z));
                    for (k, v) in state.properties() {
                        theme::kv(ui, k, RichText::new(v).monospace());
                    }
                }
                None => {
                    ui.label(RichText::new("Survole un bloc dans la vue 3D.").color(color::TEXT_DIM));
                }
            });

            ui.add_space(10.0);
            theme::section_title(ui, icons::LIST_BULLETS, "Blocs utilisés");
            theme::card(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.palette_filter)
                        .hint_text(format!("{}  Filtrer…", icons::MAGNIFYING_GLASS))
                        .desired_width(f32::INFINITY),
                );
                ui.label(
                    RichText::new("Clique sur des blocs pour ne montrer qu'eux (plusieurs possibles).")
                        .color(color::TEXT_FAINT)
                        .size(12.0),
                );
                let needle = self.palette_filter.to_lowercase();
                let total = s.block_count().max(1) as f32;
                let isolated = cx.filters.to_filter().states;
                egui::ScrollArea::vertical().id_salt("palette").max_height(320.0).show(ui, |ui| {
                    for &(st, n) in view
                        .block_counts
                        .iter()
                        .filter(|(st, _)| needle.is_empty() || s.palette[*st as usize].name().contains(&needle))
                        .take(300)
                    {
                        let state = s.palette[st as usize].clone();
                        let selected = isolated.as_ref().is_some_and(|m| m[st as usize]);
                        let row = ui
                            .horizontal(|ui| {
                                let icon = cx.resources.icons.get(&IconKey::Block(state.clone()));
                                theme::block_icon(ui, icon.as_ref(), view.palette.baked.get(st).color, 20.0);
                                let name = RichText::new(state.name()).size(13.0);
                                ui.label(if selected { name.color(color::ACCENT) } else { name });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(format_count(n)).color(color::TEXT_DIM).size(12.5))
                                        .on_hover_text(format!("{:.1} % des blocs", n as f32 / total * 100.0));
                                });
                            })
                            .response
                            .interact(Sense::click())
                            .on_hover_text(state.to_string());
                        if row.clicked() {
                            if selected {
                                // Drop every entry showing this state.
                                cx.filters.blocks.retain(|(_, m)| !m.get(st as usize).copied().unwrap_or(false));
                            } else {
                                let mut mask = vec![false; s.palette.len()];
                                mask[st as usize] = true;
                                cx.filters.toggle_blocks(&format!("Bloc {}", state.name()), Arc::from(mask));
                            }
                        }
                    }
                });
            });

            ui.add_space(10.0);
            theme::section_title(ui, icons::GAUGE, "Performances");
            theme::card(ui, |ui| {
                let (sc, fs) = (cx.viewport.scene_stats, cx.viewport.frame_stats);
                theme::kv(ui, "Images / s", format!("{:.0}", cx.viewport.fps()));
                theme::kv(ui, "Chunks visibles", format!("{} / {}", fs.visible_chunks, sc.chunks));
                theme::kv(
                    ui,
                    "Faces dessinées",
                    format!("{} / {}", format_count(fs.drawn_quads), format_count(sc.quads)),
                );
                theme::kv(ui, "Appels de dessin", fs.draw_calls.to_string());
                theme::kv(ui, "Textures", fs.texture_layers.to_string());
                theme::kv(
                    ui,
                    "Mémoire GPU",
                    format!("{} / {}", format_bytes(sc.gpu_bytes_used), format_bytes(sc.gpu_bytes_reserved)),
                );
                theme::kv(ui, "Chargement", format!("{:.0?}", doc.load_time));
            });
        });
    }
}
