//! Nettoyer: take blocks out of the schematic, three ways.
//! * **Intelligent**: the blocks nobody will ever see (terrain saved under
//!   the build, dark caves, the core of solid walls), see `litestudio_prune`.
//! * **Par hauteur**: everything below and/or above a height, typed or
//!   picked on a block in the 3D view.
//! * **Par type**: every block of the chosen types (all the water...).
//!
//! Every tab is recomputed live in the background and shares the same 3D
//! preview (schematic / after / what goes) and the same "Retirer" button,
//! pinned at the bottom of the panel: one undoable edit.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{self, Align, Layout, RichText};
use litestudio_prune::{Analysis, Config, Ground, analyse};
use litestudio_schematic::Structure;

use super::{Action, PageContext, short_id as short};
use crate::icons;
use crate::jobs::Job;
use crate::notifications::Level;
use crate::resources::IconKey;
use crate::theme::{self, color, format_count};

const RESULT_LABEL: &str = "après nettoyage";
const REMOVED_LABEL: &str = "blocs retirés par le nettoyage";
/// Block types listed under the result.
const TOP_TYPES: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Smart,
    Height,
    Types,
}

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

/// Which height a pick in the 3D view sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bound {
    Below,
    Above,
}

/// What to remove.
#[derive(Debug, Clone, PartialEq)]
enum Request {
    Smart(Config),
    /// Remove below the first Y, above the second.
    Height(Option<i32>, Option<i32>),
    Types(Vec<String>),
}

/// Inputs of a result, to know when to recompute.
#[derive(Debug, Clone, PartialEq)]
struct Key {
    revision: u64,
    request: Request,
}

struct Outcome {
    /// Smart analysis details.
    analysis: Option<Analysis>,
    removed_count: usize,
    kept: Arc<Structure>,
    removed: Arc<Structure>,
    /// (palette index, removed count), most removed first.
    per_state: Vec<(u32, u64)>,
    total: usize,
}

fn compute(
    structure: &Structure,
    request: &Request,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Outcome, String> {
    let (remove, analysis) = match request {
        Request::Smart(config) => {
            let a = analyse(structure, config, cancel)?;
            (a.remove.clone(), Some(a))
        }
        Request::Height(below, above) => {
            let remove = structure
                .positions
                .iter()
                .map(|p| below.is_some_and(|y| p.y < y) || above.is_some_and(|y| p.y > y))
                .collect();
            (remove, None)
        }
        Request::Types(ids) => {
            let drop: Vec<bool> = structure.palette.iter().map(|b| ids.iter().any(|id| b.id() == id)).collect();
            (structure.states.iter().map(|&s| drop[s as usize]).collect(), None)
        }
    };
    let mut kept = structure.clone();
    let removed_count = kept.retain_blocks(|i| !remove[i]);
    let mut removed = structure.clone();
    removed.retain_blocks(|i| remove[i]);
    let mut counts = vec![0u64; structure.palette.len()];
    for (&st, _) in structure.states.iter().zip(&remove).filter(|(_, r)| **r) {
        counts[st as usize] += 1;
    }
    let mut per_state: Vec<(u32, u64)> =
        counts.into_iter().enumerate().filter(|&(_, n)| n > 0).map(|(i, n)| (i as u32, n)).collect();
    per_state.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    Ok(Outcome {
        analysis,
        removed_count,
        kept: Arc::new(kept),
        removed: Arc::new(removed),
        per_state,
        total: structure.block_count(),
    })
}

/// Does a block name belong to a group.
type Belongs = fn(&str) -> bool;

/// Quick groups of the "Par type" tab: (label, does this block name belong).
const GROUPS: &[(&str, Belongs)] = &[
    ("Liquides", |n| matches!(n, "water" | "lava" | "bubble_column")),
    ("Végétation", |n| {
        n.ends_with("_leaves")
            || n.ends_with("_sapling")
            || n.ends_with("_tulip")
            || matches!(
                n,
                "short_grass"
                    | "grass"
                    | "tall_grass"
                    | "fern"
                    | "large_fern"
                    | "vine"
                    | "seagrass"
                    | "tall_seagrass"
                    | "kelp"
                    | "kelp_plant"
                    | "dandelion"
                    | "poppy"
                    | "blue_orchid"
                    | "allium"
                    | "azure_bluet"
                    | "oxeye_daisy"
                    | "cornflower"
                    | "lily_of_the_valley"
                    | "sunflower"
                    | "lilac"
                    | "rose_bush"
                    | "peony"
                    | "dead_bush"
                    | "moss_carpet"
                    | "glow_lichen"
                    | "hanging_roots"
                    | "spore_blossom"
                    | "lily_pad"
            )
    }),
    ("Terrain", |n| {
        matches!(
            n,
            "stone"
                | "deepslate"
                | "granite"
                | "diorite"
                | "andesite"
                | "tuff"
                | "dirt"
                | "coarse_dirt"
                | "grass_block"
                | "podzol"
                | "gravel"
                | "sand"
                | "red_sand"
                | "clay"
                | "netherrack"
                | "end_stone"
                | "bedrock"
        ) || n.ends_with("_ore")
    }),
];

pub struct PruneTool {
    tab: Tab,
    // Intelligent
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
    // Par hauteur
    below_on: bool,
    below: i32,
    above_on: bool,
    above: i32,
    picking: Option<Bound>,
    // Par type
    types: Vec<String>,
    type_filter: String,

    job: Option<(Key, Job<Outcome>)>,
    result: Option<(Key, Arc<Outcome>)>,
    show: Show,
    /// What was last sent to the viewer as a preview.
    shown: Option<(Key, Show)>,
    /// Heights initialised from the schematic bounds.
    heights_ready: bool,
}

impl Default for PruneTool {
    fn default() -> Self {
        let c = Config::default();
        Self {
            tab: Tab::Smart,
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
            below_on: true,
            below: 0,
            above_on: false,
            above: 0,
            picking: None,
            types: Vec::new(),
            type_filter: String::new(),
            job: None,
            result: None,
            show: Show::Schematic,
            shown: None,
            heights_ready: false,
        }
    }
}

impl PruneTool {
    #[cfg(test)]
    pub fn is_busy_for_test(&self) -> bool {
        self.job.is_some() || self.result.is_none()
    }

    /// `None`: the schematic, `Some(true)`: what goes, `Some(false)`: the result.
    #[cfg(test)]
    pub fn show_for_test(&mut self, removed: Option<bool>) {
        self.show = match removed {
            None => Show::Schematic,
            Some(true) => Show::Removed,
            Some(false) => Show::Result,
        };
    }

    #[cfg(test)]
    pub fn height_tab_for_test(&mut self, below: i32) {
        self.tab = Tab::Height;
        self.below_on = true;
        self.below = below;
        self.heights_ready = true;
    }

    #[cfg(test)]
    pub fn types_tab_for_test(&mut self, ids: &[&str]) {
        self.tab = Tab::Types;
        self.types = ids.iter().map(|s| s.to_string()).collect();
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

    /// "Below Y a" and "above Y b" with a > b would remove everything.
    fn heights_conflict(&self) -> bool {
        self.tab == Tab::Height && self.below_on && self.above_on && self.below > self.above
    }

    fn request(&self) -> Request {
        match self.tab {
            Tab::Smart => Request::Smart(self.config()),
            Tab::Height => Request::Height(self.below_on.then_some(self.below), self.above_on.then_some(self.above)),
            Tab::Types => {
                let mut ids = self.types.clone();
                ids.sort();
                Request::Types(ids)
            }
        }
    }

    /// Ground level found by the last automatic analysis.
    fn auto_ground(&self) -> Option<i32> {
        self.result
            .as_ref()
            .filter(|(k, _)| matches!(&k.request, Request::Smart(c) if c.ground == Ground::Auto))
            .and_then(|(_, o)| o.analysis.as_ref()?.ground_y)
    }

    fn poll(&mut self, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        if !self.heights_ready
            && let Some(b) = doc.structure().bounds()
        {
            self.below = b.min.y + (b.size().y / 4).max(1);
            self.above = b.max.y - 1;
            self.heights_ready = true;
        }
        if let Some(picked) = cx.viewport.take_picked()
            && let Some(bound) = self.picking.take()
        {
            match bound {
                Bound::Below => (self.below_on, self.below) = (true, picked.pos.y),
                Bound::Above => (self.above_on, self.above) = (true, picked.pos.y),
            }
        }
        if !cx.viewport.picking {
            self.picking = None;
        }
        if let Some(r) = self.job.as_mut().and_then(|(_, j)| j.poll()) {
            let (key, _) = self.job.take().expect("polled above");
            match r {
                Ok(o) => self.result = Some((key, Arc::new(o))),
                Err(e) => cx.notify(Level::Error, e),
            }
        }
        let key = Key { revision: doc.revision, request: self.request() };
        let up_to_date = self.result.as_ref().is_some_and(|(k, _)| *k == key);
        if !up_to_date && self.job.is_none() {
            let structure = doc.structure().clone();
            let request = key.request.clone();
            let job = Job::spawn("Analyse du nettoyage", &cx.ctx, move |job| {
                compute(&structure, &request, job.cancel_flag())
            });
            self.job = Some((key, job));
        }
    }

    /// Keep the 3D view in sync with `show` and the latest result.
    fn sync_preview(&mut self, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        let ours = doc.preview.as_ref().is_some_and(|p| p.label == RESULT_LABEL || p.label == REMOVED_LABEL);
        // The preview was closed from the banner, or another one took over.
        if self.shown.as_ref().is_some_and(|(_, s)| *s != Show::Schematic) && !ours && !cx.busy {
            self.show = Show::Schematic;
            self.shown = None;
            return;
        }
        let Some((key, outcome)) = &self.result else { return };
        if key.revision != doc.revision || cx.busy || self.shown.as_ref() == Some(&(key.clone(), self.show)) {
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
        self.shown = Some((key.clone(), self.show));
    }

    pub fn panel(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        if self.tab != Tab::Height && self.picking.take().is_some() {
            cx.viewport.picking = false;
        }
        self.poll(cx);
        let Some(doc) = cx.doc else { return };
        let current = self.result.clone().filter(|(k, _)| k.revision == doc.revision && k.request == self.request());

        // Pinned at the bottom: preview and the action.
        theme::footer(ui, "prune", |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::icon(icons::EYE, 15.0).color(color::TEXT_DIM));
                theme::segmented(
                    ui,
                    &mut self.show,
                    &[(Show::Schematic, "Schematic"), (Show::Result, "Après"), (Show::Removed, "Ce qui part")],
                );
            });
            ui.add_space(6.0);
            let n = current.as_ref().map_or(0, |(_, o)| o.removed_count);
            let enabled = n > 0 && !cx.busy && !self.heights_conflict();
            let r = ui.add_enabled_ui(enabled, |ui| {
                theme::primary_button(ui, format!("{}  Retirer {} blocs", icons::TRASH, format_count(n as u64)))
                    .on_hover_text("Modifie la schematic (annulable avec Ctrl+Z). Pense à l'exporter ensuite.")
            });
            if r.inner.clicked()
                && let Some((key, o)) = &current
            {
                let n = format_count(o.removed_count as u64);
                let label = match &key.request {
                    Request::Smart(_) => format!("Nettoyage : {n} blocs enfouis retirés"),
                    Request::Height(below, above) => {
                        let mut parts = Vec::new();
                        if let Some(y) = below {
                            parts.push(format!("sous Y {y}"));
                        }
                        if let Some(y) = above {
                            parts.push(format!("au-dessus de Y {y}"));
                        }
                        format!("Coupé {} ({n} blocs)", parts.join(" et "))
                    }
                    Request::Types(ids) => {
                        let names: Vec<&str> = ids.iter().map(|id| short(id)).collect();
                        let what = if names.len() <= 3 { names.join(", ") } else { format!("{} types", names.len()) };
                        format!("Supprimé : {what} ({n} blocs)")
                    }
                };
                cx.push(Action::Edit { label, structure: o.kept.clone() });
                self.show = Show::Schematic;
                self.shown = None;
            }
        });

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            theme::segmented(
                ui,
                &mut self.tab,
                &[(Tab::Smart, "Intelligent"), (Tab::Height, "Par hauteur"), (Tab::Types, "Par type")],
            );
            ui.add_space(6.0);
            match self.tab {
                Tab::Smart => self.smart_ui(ui, cx),
                Tab::Height => self.height_ui(ui, cx),
                Tab::Types => self.types_ui(ui, cx),
            }
            ui.add_space(10.0);
            theme::section_title(ui, icons::CHART_LINE_UP, "Résultat");
            result_card(ui, cx, current.as_ref().map(|(_, o)| o.as_ref()), self.job.is_some());
        });
        self.sync_preview(cx);
    }

    fn smart_ui(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        ui.label(
            RichText::new(
                "Retire les blocs que personne ne verra jamais : terrain sous la construction, grottes restées \
                 dans le noir, cœur des murs pleins. Tout ce qui touche l'air visible (ciel, chemins, tunnels, \
                 pièces, eau) est gardé sur l'épaisseur choisie, quel que soit le type de bloc.",
            )
            .color(color::TEXT_DIM)
            .size(12.5),
        );
        ui.add_space(6.0);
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
            if self.dark {
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.add(egui::Slider::new(&mut self.min_light, 1..=12).text("lumière minimale")).on_hover_text(
                        "1 : le moindre éclairage suffit. Plus haut : seules les zones bien éclairées comptent.",
                    );
                });
            }
            ui.add_space(4.0);
            ui.label("Sol autour de la construction").on_hover_text(
                "Quand la construction a été découpée de son terrain (île, vide tout autour jusqu'en bas), \
                 l'air autour d'elle sous ce niveau compte comme du terrain : ses flancs et son dessous ne sont \
                 plus « visibles ». Auto : la hauteur où la construction rencontre le vide.",
            );
            let auto = self.auto_ground();
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                let auto_label = auto.map_or_else(|| "Auto".to_owned(), |y| format!("Auto (Y {y})"));
                if ui.selectable_label(self.ground == GroundMode::Auto, auto_label).clicked() {
                    self.ground = GroundMode::Auto;
                }
                if ui.selectable_label(self.ground == GroundMode::Manual, "Choisir").clicked() {
                    if self.ground != GroundMode::Manual
                        && let Some(y) = auto
                    {
                        self.ground_y = y;
                    }
                    self.ground = GroundMode::Manual;
                }
                if ui
                    .selectable_label(self.ground == GroundMode::Off, "Aucun")
                    .on_hover_text("Construction flottante : ses flancs et son dessous se voient.")
                    .clicked()
                {
                    self.ground = GroundMode::Off;
                }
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
            egui::CollapsingHeader::new(RichText::new("Protections").color(color::TEXT_DIM))
                .id_salt("prune-protections")
                .show(ui, |ui| {
                    ui.checkbox(&mut self.keep_block_entities, "Garder les blocs à contenu")
                        .on_hover_text("Coffres, tonneaux, panneaux, spawners… même enfouis.");
                    ui.checkbox(&mut self.pockets, "Garder les cavités fermées").on_hover_text(
                        "Une poche d'air sans accès au ciel ni lumière compte comme de l'air visible à partir de \
                         cette taille.",
                    );
                    if self.pockets {
                        ui.horizontal(|ui| {
                            ui.add_space(24.0);
                            ui.label(RichText::new("à partir de").color(color::TEXT_DIM));
                            ui.add(egui::DragValue::new(&mut self.min_pocket).range(1..=1_000_000).speed(4.0));
                            ui.label(RichText::new("blocs d'air").color(color::TEXT_DIM));
                        });
                    }
                    let bounds = doc.structure().bounds();
                    if ui.checkbox(&mut self.limit_y, "Ne rien retirer au-dessus d'une hauteur").changed()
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
        });
    }

    fn height_ui(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        let Some(b) = doc.structure().bounds() else { return };
        ui.label(
            RichText::new(
                "Retire tout ce qui est sous une hauteur et/ou au-dessus d'une autre. Tape la valeur, ou clique \
                 sur la cible puis sur un bloc dans la vue 3D pour prendre sa hauteur.",
            )
            .color(color::TEXT_DIM)
            .size(12.5),
        );
        ui.add_space(6.0);
        let range = b.min.y..=b.max.y - 1;
        theme::card(ui, |ui| {
            for (bound, label, on, y) in [
                (Bound::Below, "Retirer sous Y", &mut self.below_on, &mut self.below),
                (Bound::Above, "Retirer au-dessus de Y", &mut self.above_on, &mut self.above),
            ] {
                ui.horizontal(|ui| {
                    ui.checkbox(on, label);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let picking = self.picking == Some(bound);
                        let pick = ui
                            .add(egui::Button::new(theme::icon(icons::EYEDROPPER, 15.0).color(if picking {
                                color::ACCENT
                            } else {
                                color::TEXT
                            })))
                            .on_hover_text(
                                "Choisir la hauteur en cliquant sur un bloc dans la vue 3D (Échap : annuler)",
                            );
                        if pick.clicked() {
                            if picking {
                                self.picking = None;
                                cx.viewport.picking = false;
                            } else {
                                self.picking = Some(bound);
                                cx.viewport.picking = true;
                            }
                        }
                        ui.add(egui::DragValue::new(y).range(range.clone()).speed(0.2));
                    });
                });
                if self.picking == Some(bound) {
                    ui.label(RichText::new("Clique sur un bloc dans la vue 3D…").color(color::ACCENT).size(12.0));
                }
            }
            ui.add_space(2.0);
            if self.heights_conflict() {
                ui.label(
                    RichText::new(format!(
                        "{}  La limite basse (Y {}) est au-dessus de la limite haute (Y {}) : tout serait retiré.",
                        icons::WARNING,
                        self.below,
                        self.above
                    ))
                    .color(color::WARNING)
                    .size(12.0),
                );
            }
            let kept = match (self.below_on, self.above_on) {
                (true, true) => format!("Garde de Y {} à Y {}", self.below, self.above),
                (true, false) => format!("Garde à partir de Y {}", self.below),
                (false, true) => format!("Garde jusqu'à Y {}", self.above),
                (false, false) => "Coche au moins une limite.".to_owned(),
            };
            ui.label(
                RichText::new(format!("{kept}  ·  schematic de Y {} à Y {}", b.min.y, b.max.y - 1))
                    .color(color::TEXT_FAINT)
                    .size(12.0),
            );
        });
    }

    fn types_ui(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        let s = doc.structure();
        ui.label(
            RichText::new("Retire tous les blocs des types cochés (toute l'eau, toute la végétation…).")
                .color(color::TEXT_DIM)
                .size(12.5),
        );
        ui.add_space(6.0);
        // Types present, most used first.
        let mut counts: HashMap<&str, (u64, u32)> = HashMap::new();
        for &(st, n) in doc.view.block_counts.iter() {
            let e = counts.entry(s.palette[st as usize].id()).or_insert((0, st));
            e.0 += n;
        }
        let mut present: Vec<(&str, u64, u32)> = counts.into_iter().map(|(id, (n, st))| (id, n, st)).collect();
        present.sort_by_key(|&(id, n, _)| (std::cmp::Reverse(n), id));
        self.types.retain(|id| present.iter().any(|(p, _, _)| p == id));

        ui.horizontal_wrapped(|ui| {
            for (label, belongs) in GROUPS {
                let ids: Vec<&str> = present.iter().map(|p| p.0).filter(|id| belongs(short(id))).collect();
                if ids.is_empty() {
                    continue;
                }
                let all = ids.iter().all(|id| self.types.iter().any(|t| t == id));
                if ui
                    .selectable_label(all, format!("{label} ({})", ids.len()))
                    .on_hover_text(ids.iter().map(|id| short(id)).collect::<Vec<_>>().join(", "))
                    .clicked()
                {
                    if all {
                        self.types.retain(|t| !ids.contains(&t.as_str()));
                    } else {
                        for id in ids {
                            if !self.types.iter().any(|t| t == id) {
                                self.types.push(id.to_owned());
                            }
                        }
                    }
                }
            }
            if !self.types.is_empty() && ui.small_button("Tout décocher").clicked() {
                self.types.clear();
            }
        });
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.type_filter)
                .id(crate::pages::search_id())
                .hint_text(format!("{}  Filtrer…", icons::MAGNIFYING_GLASS))
                .desired_width(f32::INFINITY),
        );
        let needle = self.type_filter.to_lowercase();
        egui::ScrollArea::vertical().id_salt("prune-types").max_height(320.0).show(ui, |ui| {
            for &(id, n, st) in present.iter().filter(|p| needle.is_empty() || p.0.contains(&needle)) {
                let mut on = self.types.iter().any(|t| t == id);
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut on, "").changed() {
                        if on {
                            self.types.push(id.to_owned());
                        } else {
                            self.types.retain(|t| t != id);
                        }
                    }
                    let state = s.palette[st as usize].clone();
                    let icon = cx.resources.icons.get(&IconKey::Block(state));
                    theme::block_icon(ui, icon.as_ref(), doc.view.palette.baked.get(st).color, 18.0);
                    ui.label(RichText::new(short(id)).size(13.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(format_count(n)).color(color::TEXT_DIM).size(12.5));
                    });
                });
            }
        });
    }
}

fn result_card(ui: &mut egui::Ui, cx: &mut PageContext, outcome: Option<&Outcome>, running: bool) {
    let Some(doc) = cx.doc else { return };
    theme::card(ui, |ui| {
        let Some(o) = outcome else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(if running { "Analyse…" } else { "…" }).color(color::TEXT_DIM));
            });
            return;
        };
        let fraction = o.removed_count as f32 / o.total.max(1) as f32;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{} blocs retirés", format_count(o.removed_count as u64))).size(20.0).strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{:.1} %", fraction * 100.0)).color(color::TEXT_DIM));
            });
        });
        theme::meter(ui, fraction, color::ACCENT);
        ui.add_space(4.0);
        theme::kv(ui, "Blocs gardés", format_count((o.total - o.removed_count) as u64));
        theme::kv(ui, "Économie", format!("≈ {} stacks", format_count(o.removed_count.div_ceil(64) as u64)));
        if let Some(a) = &o.analysis {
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
        }
        if o.per_state.is_empty() {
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
                RichText::new(format!("et {} autres", o.per_state.len() - TOP_TYPES))
                    .color(color::TEXT_FAINT)
                    .size(12.0),
            );
        }
    });
}
