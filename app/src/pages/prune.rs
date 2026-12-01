//! Smart removal: take out the blocks nobody will ever see (terrain saved
//! under the build, the core of solid walls...), keeping everything that
//! touches visible air. Recomputed live as the settings change; nothing
//! changes until "Retirer", which is one undoable edit.

use std::sync::Arc;

use eframe::egui::{self, Align, Layout, RichText};
use litestudio_prune::{Analysis, Config, Ground, analyse};
use litestudio_schematic::Structure;

use super::{Action, PageContext};
use crate::icons;
use crate::jobs::Job;
use crate::notifications::Level;
use crate::resources::IconKey;
use crate::theme::{self, color, format_count};

const RESULT_LABEL: &str = "après nettoyage";
const REMOVED_LABEL: &str = "blocs retirés par le nettoyage";
/// Block types listed under the result.
const TOP_TYPES: usize = 8;

/// What the 3D view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Show {
    Schematic,
    Result,
    Removed,
}

impl Show {
    fn label(self) -> Option<&'static str> {
        match self {
            Show::Schematic => None,
            Show::Result => Some(RESULT_LABEL),
            Show::Removed => Some(REMOVED_LABEL),
        }
    }
}

/// How the ground level around the build is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroundMode {
    Auto,
    Manual,
    Off,
}

/// Inputs of an analysis, to know when to recompute.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Key {
    revision: u64,
    config: Config,
}

struct Outcome {
    analysis: Analysis,
    kept: Arc<Structure>,
    removed: Arc<Structure>,
    /// (palette index, removed count), most removed first.
    per_state: Vec<(u32, u64)>,
    total: usize,
}

pub struct PruneTool {
    skin: u8,
    keep_block_entities: bool,
    pockets: bool,
    min_pocket: u32,
    limit_y: bool,
    y_max: i32,
    dark: bool,
    min_light: u8,
    ground: GroundMode,
    ground_y: i32,
    job: Option<(Key, Job<Outcome>)>,
    result: Option<(Key, Arc<Outcome>)>,
    show: Show,
    /// What was last sent to the viewer as a preview.
    shown: Option<(Key, Show)>,
}

impl Default for PruneTool {
    fn default() -> Self {
        let c = Config::default();
        Self {
            skin: c.skin,
            keep_block_entities: c.keep_block_entities,
            pockets: false,
            min_pocket: 64,
            limit_y: false,
            y_max: 0,
            dark: c.min_light > 0,
            min_light: c.min_light.max(1),
            ground: GroundMode::Auto,
            ground_y: 0,
            job: None,
            result: None,
            show: Show::Schematic,
            shown: None,
        }
    }
}

impl PruneTool {
    #[cfg(test)]
    pub fn is_busy_for_test(&self) -> bool {
        self.job.is_some() || self.result.is_none()
    }

    #[cfg(test)]
    /// `None`: the schematic, `Some(true)`: what goes, `Some(false)`: the result.
    pub fn show_for_test(&mut self, removed: Option<bool>) {
        self.show = match removed {
            None => Show::Schematic,
            Some(true) => Show::Removed,
            Some(false) => Show::Result,
        };
    }

    fn config(&self) -> Config {
        Config {
            skin: self.skin,
            min_pocket: if self.pockets { self.min_pocket } else { 0 },
            keep_block_entities: self.keep_block_entities,
            y_max: self.limit_y.then_some(self.y_max),
            ground: match self.ground {
                GroundMode::Auto => Ground::Auto,
                GroundMode::Manual => Ground::At(self.ground_y),
                GroundMode::Off => Ground::None,
            },
            min_light: if self.dark { self.min_light } else { 0 },
        }
    }

    /// Ground level found by the last automatic analysis.
    fn auto_ground(&self) -> Option<i32> {
        self.result.as_ref().filter(|(k, _)| k.config.ground == Ground::Auto).and_then(|(_, o)| o.analysis.ground_y)
    }

    fn poll(&mut self, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        if let Some(r) = self.job.as_mut().and_then(|(_, j)| j.poll()) {
            let (key, _) = self.job.take().expect("polled above");
            match r {
                Ok(o) => self.result = Some((key, Arc::new(o))),
                Err(e) => cx.notify(Level::Error, e),
            }
        }
        let key = Key { revision: doc.revision, config: self.config() };
        let up_to_date = self.result.as_ref().is_some_and(|(k, _)| *k == key);
        if !up_to_date && self.job.is_none() {
            let structure = doc.structure().clone();
            let config = key.config;
            let job = Job::spawn("Analyse des blocs enfouis", &cx.ctx, move |job| {
                let analysis = analyse(&structure, &config, job.cancel_flag())?;
                let kept = Arc::new(analysis.kept(&structure));
                let removed = Arc::new(analysis.removed_only(&structure));
                let mut per_state: Vec<(u32, u64)> = analysis
                    .removed_per_state(&structure)
                    .into_iter()
                    .enumerate()
                    .filter(|&(_, n)| n > 0)
                    .map(|(i, n)| (i as u32, n))
                    .collect();
                per_state.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
                Ok(Outcome { analysis, kept, removed, per_state, total: structure.block_count() })
            });
            self.job = Some((key, job));
        }
    }

    /// Keep the 3D view in sync with `show` and the latest result.
    fn sync_preview(&mut self, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        let ours = doc.preview.as_ref().is_some_and(|p| p.label == RESULT_LABEL || p.label == REMOVED_LABEL);
        // The preview was closed from the banner, or another one took over.
        if self.shown.is_some_and(|(_, s)| s != Show::Schematic) && !ours && !cx.busy {
            self.show = Show::Schematic;
            self.shown = None;
            return;
        }
        let Some((key, outcome)) = &self.result else { return };
        if key.revision != doc.revision || cx.busy || self.shown == Some((*key, self.show)) {
            return;
        }
        match self.show.label() {
            Some(label) => {
                let s = if self.show == Show::Result { &outcome.kept } else { &outcome.removed };
                cx.push(Action::Preview(Some((label.to_owned(), s.clone()))));
            }
            None if ours => cx.push(Action::Preview(None)),
            None => {}
        }
        self.shown = Some((*key, self.show));
    }

    pub fn panel(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        self.poll(cx);
        let Some(doc) = cx.doc else { return };
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.label(
                RichText::new(
                    "Retire les blocs que personne ne verra jamais : le terrain enregistré sous la construction, \
                     le cœur des murs pleins… Tout ce qui touche l'air visible (ciel, chemins, tunnels, pièces, eau) \
                     est gardé, sur l'épaisseur choisie. Le dessous et les côtés de la schematic comptent comme du \
                     terrain : la pierre coupée par la sélection n'est pas « visible ». Les grottes restées dans le \
                     noir et le vide autour d'une construction découpée de son terrain aussi.",
                )
                .color(color::TEXT_DIM)
                .size(12.5),
            );
            ui.add_space(8.0);

            theme::section_title(ui, icons::SLIDERS_HORIZONTAL, "Réglages");
            theme::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Épaisseur gardée");
                    ui.add(egui::Slider::new(&mut self.skin, 1..=6).suffix(" bloc(s)"));
                })
                .response
                .on_hover_text(
                    "Nombre de couches gardées contre l'air visible. 1 : seulement la surface ; \
                     2 ou plus : une marge pour ne pas voir de trou en creusant à côté.",
                );
                ui.add_space(4.0);
                ui.checkbox(&mut self.dark, "Ignorer les grottes sombres").on_hover_text(
                    "L'air ne compte que s'il est éclairé comme dans le jeu : par le ciel (la lumière baisse d'un \
                     niveau par bloc en s'éloignant d'une ouverture) ou par une source posée (torche, lanterne, \
                     glowstone…). Les grottes naturelles, noires passé leur entrée, partent ; un tunnel ou une pièce \
                     éclairés restent, même fermés. Lave, magma et lichen lumineux ne comptent pas.",
                );
                ui.add_enabled_ui(self.dark, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        ui.add(egui::Slider::new(&mut self.min_light, 1..=12).text("lumière minimale")).on_hover_text(
                            "1 : le moindre éclairage suffit. Plus haut : seules les zones bien éclairées comptent.",
                        );
                    });
                });
                ui.add_space(4.0);
                ui.label("Sol autour de la construction").on_hover_text(
                    "Quand la construction a été découpée de son terrain (île, vide tout autour jusqu'en bas), \
                     l'air autour d'elle sous ce niveau compte comme du terrain : ses flancs et son dessous ne sont \
                     plus « visibles ». Auto : la hauteur où la construction rencontre le vide.",
                );
                let auto = self.auto_ground();
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(24.0);
                    let auto_label = match auto {
                        Some(y) => format!("Auto (Y {y})"),
                        None => "Auto".to_owned(),
                    };
                    ui.selectable_value(&mut self.ground, GroundMode::Auto, auto_label);
                    if ui.selectable_value(&mut self.ground, GroundMode::Manual, "Choisir").clicked()
                        && let Some(y) = auto
                    {
                        self.ground_y = y;
                    }
                    ui.selectable_value(&mut self.ground, GroundMode::Off, "Aucun")
                        .on_hover_text("Construction flottante : ses flancs et son dessous se voient.");
                });
                if self.ground == GroundMode::Manual
                    && let Some(b) = doc.structure().bounds()
                {
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        ui.add(
                            egui::Slider::new(&mut self.ground_y, b.min.y..=b.max.y - 1)
                                .text("Y du sol")
                                .clamping(egui::SliderClamping::Always),
                        );
                    });
                }
                ui.add_space(4.0);
                ui.checkbox(&mut self.keep_block_entities, "Garder les blocs à contenu")
                    .on_hover_text("Coffres, tonneaux, panneaux, spawners… même enfouis.");
                ui.checkbox(&mut self.pockets, "Garder les cavités fermées").on_hover_text(
                    "Une poche d'air sans accès au ciel (pièce secrète, cave scellée) compte comme de l'air visible \
                     à partir de cette taille. Les petites grottes naturelles restent du remplissage.",
                );
                ui.add_enabled_ui(self.pockets, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        ui.label(RichText::new("à partir de").color(color::TEXT_DIM));
                        ui.add(egui::DragValue::new(&mut self.min_pocket).range(1..=1_000_000).speed(4.0));
                        ui.label(RichText::new("blocs d'air").color(color::TEXT_DIM));
                    });
                });
                let bounds = doc.structure().bounds();
                if ui
                    .checkbox(&mut self.limit_y, "Ne rien retirer au-dessus d'une hauteur")
                    .on_hover_text("Protège tout ce qui est au-dessus du Y choisi.")
                    .changed()
                    && self.limit_y
                    && let Some(b) = bounds
                {
                    self.y_max = self.y_max.clamp(b.min.y, b.max.y - 1);
                }
                if self.limit_y
                    && let Some(b) = bounds
                {
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        ui.add(
                            egui::Slider::new(&mut self.y_max, b.min.y..=b.max.y - 1)
                                .text("Y max")
                                .clamping(egui::SliderClamping::Always),
                        );
                    });
                }
            });

            ui.add_space(10.0);
            theme::section_title(ui, icons::BROOM, "Résultat");
            theme::card(ui, |ui| {
                let Some((key, o)) = self.result.clone() else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Analyse…");
                    });
                    return;
                };
                let stale = key.revision != doc.revision || key.config != self.config();
                if stale {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Mise à jour…").color(color::TEXT_DIM));
                    });
                }
                let a = &o.analysis;
                let fraction = a.removed as f32 / o.total.max(1) as f32;
                ui.label(
                    RichText::new(format!("{} blocs retirés", format_count(a.removed as u64))).size(22.0).strong(),
                );
                theme::meter(ui, fraction, color::ACCENT);
                ui.add_space(4.0);
                theme::kv(ui, "Part de la schematic", format!("{:.1} %", fraction * 100.0));
                theme::kv(ui, "Blocs gardés", format_count((o.total - a.removed) as u64));
                theme::kv(ui, "Économie", format!("≈ {} stacks", format_count(a.removed.div_ceil(64) as u64)));
                if let Some(y) = a.ground_y {
                    theme::kv(ui, "Sol autour", format!("Y {y}"));
                }
                if a.pockets > 0 {
                    theme::kv(
                        ui,
                        "Cavités fermées gardées",
                        format!("{} sur {}", format_count(a.pockets_kept as u64), format_count(a.pockets as u64)),
                    );
                }
                if o.per_state.is_empty() || stale {
                    return;
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Les plus retirés").color(color::TEXT_DIM).size(12.0));
                let s = doc.structure();
                for &(st, n) in o.per_state.iter().take(TOP_TYPES) {
                    let state = &s.palette[st as usize];
                    ui.horizontal(|ui| {
                        let icon = cx.resources.icons.get(&IconKey::Block(state.clone()));
                        theme::block_icon(ui, icon.as_ref(), doc.view.palette.baked.get(st).color, 18.0);
                        ui.label(RichText::new(state.name()).size(13.0)).on_hover_text(state.to_string());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(format_count(n)).color(color::TEXT_DIM).size(12.5));
                        });
                    });
                }
                if o.per_state.len() > TOP_TYPES {
                    ui.label(
                        RichText::new(format!("et {} autres types", o.per_state.len() - TOP_TYPES))
                            .color(color::TEXT_FAINT)
                            .size(12.0),
                    );
                }
            });

            ui.add_space(10.0);
            theme::section_title(ui, icons::EYE, "Vue 3D");
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.show, Show::Schematic, "Schematic");
                ui.selectable_value(&mut self.show, Show::Result, "Après nettoyage");
                ui.selectable_value(&mut self.show, Show::Removed, "Ce qui part");
            });
            ui.label(
                RichText::new(
                    "Astuce : la vue par couche (Page préc. / Page suiv.) montre le résultat en coupe, \
                     pour vérifier tunnels et sous-sols.",
                )
                .color(color::TEXT_FAINT)
                .size(12.0),
            );

            let Some((key, o)) = self.result.clone() else { return };
            if key.revision != doc.revision || key.config != self.config() || o.analysis.removed == 0 {
                return;
            }
            ui.add_space(12.0);
            ui.add_enabled_ui(!cx.busy, |ui| {
                if theme::primary_button(
                    ui,
                    format!("{}  Retirer {} blocs", icons::TRASH, format_count(o.analysis.removed as u64)),
                )
                .on_hover_text("Modifie la schematic (annulable avec Ctrl+Z). Pense à l'exporter ensuite.")
                .clicked()
                {
                    let label =
                        format!("Nettoyage : {} blocs enfouis retirés", format_count(o.analysis.removed as u64));
                    cx.push(Action::Edit { label, structure: o.kept.clone() });
                    self.show = Show::Schematic;
                    self.shown = None;
                }
            });
        });
        self.sync_preview(cx);
    }
}
