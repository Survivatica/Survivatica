//! Survival split tool: parameters, run in the background, select regions,
//! show only the selection, inspect materials, export.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, Layout, RichText, Sense, Vec2};
use litestudio_materials::{BlockItemResolver, FluidPolicy, MaterialLine, SHULKER_CAPACITY_SLOTS, slots_for};
use litestudio_schematic::{BlockBox, Litematic, Structure};
use litestudio_split::{PartitionParams, RegionShape, SplitError, SplitResult, VerifyReport};

use super::PageContext;
use crate::jobs::Job;
use crate::notifications::Level;
use crate::resources::IconKey;
use crate::settings::Settings;
use crate::theme::{self, color, format_count};
use crate::viewport::OverlayBox;
use crate::{dialogs, icons};

const CANCELLED: &str = "Découpage annulé";
const SELECTION_FILTER: &str = "Régions affichées";
/// Floating islands outlined at most.
const MAX_ISLAND_BOXES: usize = 2000;

/// Capacity presets: (slots, label, tooltip).
const PRESETS: [(u32, &str, &str); 3] = [
    (SHULKER_CAPACITY_SLOTS, "64 shulkers", "64 shulker boxes × 27 slots = 1 728 slots"),
    (27 * 27, "27 shulkers", "27 shulker boxes × 27 slots = 729 slots (une shulker remplie de shulkers)"),
    (27, "1 shulker", "Une seule shulker box : 27 slots"),
];

struct Outcome {
    structure: Arc<Structure>,
    /// Document revision the split was computed for.
    revision: u64,
    result: SplitResult,
    verify: VerifyReport,
    elapsed: Duration,
}

enum ExportKind {
    All,
    Selection(Vec<usize>),
    PerRegion,
}

pub struct SplitTool {
    capacity: u32,
    limit_span: bool,
    max_span: u32,
    fluids_as_buckets: bool,
    floors: bool,
    job: Option<Job<Outcome>>,
    outcome: Option<Outcome>,
    /// Regions shown alone (indices into the result); empty: everything.
    selected: BTreeSet<usize>,
    /// Anchor for shift-click range selection.
    anchor: Option<usize>,
    /// The selection changed: frame it from the isometric viewpoint.
    reframe: bool,
    /// Whether our region filter was active last frame (to notice when the
    /// user removes it from the status bar).
    filter_applied: bool,
    show_boxes: bool,
    dialog: Option<(ExportKind, Job<Option<PathBuf>>)>,
    writing: Option<Job<String>>,
}

impl SplitTool {
    pub fn new(settings: &Settings) -> Self {
        Self {
            capacity: settings.split_capacity,
            limit_span: settings.split_max_span.is_some(),
            max_span: settings.split_max_span.unwrap_or(64),
            fluids_as_buckets: settings.split_fluids_as_buckets,
            floors: settings.split_floors,
            job: None,
            outcome: None,
            selected: BTreeSet::new(),
            anchor: None,
            reframe: false,
            filter_applied: false,
            show_boxes: true,
            dialog: None,
            writing: None,
        }
    }

    /// Forget results (a new document was opened).
    pub fn reset(&mut self) {
        if let Some(j) = &self.job {
            j.cancel();
        }
        self.job = None;
        self.outcome = None;
        self.selected.clear();
        self.anchor = None;
    }

    /// Progress of the running split, if any.
    pub fn progress(&self) -> Option<f32> {
        self.job.as_ref().map(Job::progress)
    }

    #[cfg(test)]
    pub fn set_capacity_for_test(&mut self, capacity: u32) {
        self.capacity = capacity;
    }

    #[cfg(test)]
    pub fn select_for_test(&mut self, regions: &[usize]) {
        select(&mut self.selected, &mut self.reframe, regions.iter().copied().collect());
    }

    fn resolver(&self) -> BlockItemResolver {
        BlockItemResolver::new(if self.fluids_as_buckets { FluidPolicy::Bucket } else { FluidPolicy::Ignore })
    }

    fn params(&self) -> PartitionParams {
        PartitionParams {
            capacity: self.capacity,
            max_span: self.limit_span.then_some(self.max_span),
            shape: if self.floors { RegionShape::Floors } else { RegionShape::Sectors },
            ..PartitionParams::default()
        }
    }

    pub(crate) fn start(&mut self, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        let structure = doc.structure().clone();
        let revision = doc.revision;
        let (params, resolver) = (self.params(), self.resolver());
        cx.settings.split_capacity = self.capacity;
        cx.settings.split_max_span = params.max_span;
        cx.settings.split_fluids_as_buckets = self.fluids_as_buckets;
        cx.settings.split_floors = self.floors;
        self.selected.clear();
        self.job = Some(Job::spawn("Découpage", &cx.ctx, move |job| {
            let t = Instant::now();
            let result = litestudio_split::split(
                &structure,
                &params,
                &resolver,
                &|p| job.set_progress(p * 0.9),
                job.cancel_flag(),
            )
            .map_err(|e| match e {
                SplitError::Cancelled => CANCELLED.to_owned(),
                e => e.to_string(),
            })?;
            // Independent check: rebuild the file in memory and compare with the original.
            let lit = litestudio_split::to_litematic(&structure, &result).map_err(|e| e.to_string())?;
            let back = Structure::from_litematic(&lit).map_err(|e| e.to_string())?;
            let verify = litestudio_split::verify(&structure, &back, Some(params.capacity), &resolver);
            job.set_progress(1.0);
            Ok(Outcome { structure, revision, result, verify, elapsed: t.elapsed() })
        }));
    }

    fn poll(&mut self, cx: &mut PageContext) {
        if let Some(r) = self.job.as_mut().and_then(Job::poll) {
            self.job = None;
            match r {
                Ok(o) => {
                    let (level, msg) = if o.verify.ok {
                        (Level::Success, format!("{} régions, vérification exacte OK", o.result.regions.len()))
                    } else {
                        (Level::Error, format!("Vérification échouée : {}", o.verify.errors.join(" ; ")))
                    };
                    cx.notify(level, msg);
                    self.selected.clear();
                    self.anchor = None;
                    self.outcome = Some(o);
                }
                Err(e) if e == CANCELLED => cx.notify(Level::Info, e),
                Err(e) => cx.notify(Level::Error, e),
            }
        }
        if let Some((_, job)) = &mut self.dialog
            && let Some(r) = job.poll()
        {
            let (kind, _) = self.dialog.take().expect("polled above");
            if let (Ok(Some(path)), Some(o)) = (r, &self.outcome) {
                self.writing = Some(write_job(&cx.ctx, kind, path, o));
            }
        }
        if let Some(r) = self.writing.as_mut().and_then(Job::poll) {
            self.writing = None;
            match r {
                Ok(msg) => cx.notify(Level::Success, msg),
                Err(e) => cx.notify(Level::Error, e),
            }
        }
    }

    /// Called every frame whatever the active tool: collects background
    /// results, keeps the "only the selection" filter, and returns the region
    /// boxes to draw.
    pub fn tick(&mut self, cx: &mut PageContext, visible: bool) -> Vec<OverlayBox> {
        self.poll(cx);
        let current =
            self.outcome.as_ref().filter(|o| cx.doc.is_some_and(|d| d.revision == o.revision && d.preview.is_none()));
        let only = !self.selected.is_empty();
        let mut overlays: Vec<OverlayBox> = match current {
            Some(o) if self.show_boxes && (visible || only) => o
                .result
                .regions
                .iter()
                .enumerate()
                .filter(|(i, _)| !only || self.selected.contains(i))
                .map(|(i, r)| {
                    let c = region_color(i);
                    OverlayBox { bounds: r.bounds, color: [c.r(), c.g(), c.b(), 1.0] }
                })
                .collect(),
            _ => Vec::new(),
        };
        // Floating islands of the regions shown, in orange.
        if let Some(o) = current
            && visible
        {
            overlays.extend(
                o.result
                    .regions
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !only || self.selected.contains(i))
                    .flat_map(|(_, r)| r.islands.iter())
                    .take(MAX_ISLAND_BOXES)
                    .map(|&b| OverlayBox { bounds: b, color: [1.0, 0.55, 0.1, 1.0] }),
            );
        }

        let ours = cx.filters.has_region_entry(SELECTION_FILTER);
        if self.filter_applied && !ours {
            // Removed from the status bar: show everything again.
            self.selected.clear();
        }
        self.filter_applied = false;
        match current {
            Some(o) if only => {
                let boxes: Vec<BlockBox> = self.selected.iter().map(|&i| o.result.regions[i].bounds).collect();
                let label = format!("{SELECTION_FILTER} ({})", boxes.len());
                cx.filters.set_region_entry(SELECTION_FILTER, Some((label, Arc::from(boxes))));
                self.filter_applied = true;
            }
            _ if ours => cx.filters.set_region_entry(SELECTION_FILTER, None),
            _ => {}
        }
        if std::mem::take(&mut self.reframe)
            && let Some(o) = current
        {
            let shown = if only {
                self.selected.iter().map(|&i| o.result.regions[i].bounds).reduce(|a, b| a.union(&b))
            } else {
                o.result.regions.iter().map(|r| r.bounds).reduce(|a, b| a.union(&b))
            };
            if let Some(b) = shown {
                cx.viewport.frame_iso(b);
            }
        }
        overlays
    }

    pub fn panel(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        theme::footer(ui, "split", |ui| self.actions_ui(ui, cx));
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // Settings fold away once there is a result, to leave room for the regions.
            let has_result = self.outcome.is_some();
            egui::CollapsingHeader::new(RichText::new(format!("{}  Réglages", icons::SLIDERS_HORIZONTAL)).strong())
                .id_salt(("split-settings", has_result))
                .default_open(!has_result)
                .show(ui, |ui| self.params_ui(ui, cx));
            ui.add_space(12.0);
            self.results_ui(ui, cx);
        });
    }

    /// Pinned at the bottom, on one row: split, then export.
    fn actions_ui(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        ui.horizontal(|ui| {
            // Not while an export of the current result is being chosen or written.
            let exporting = self.dialog.is_some() || self.writing.is_some();
            ui.add_enabled_ui(self.job.is_none() && !cx.busy && !exporting, |ui| {
                let label = if self.outcome.is_some() { "Redécouper" } else { "Découper" };
                if theme::primary_button(ui, format!("{}  {label}", icons::SCISSORS)).clicked() {
                    self.start(cx);
                }
            });
            if let Some(job) = &self.job {
                if ui.button(format!("{}  Annuler", icons::STOP)).clicked() {
                    job.cancel();
                }
                ui.add(egui::ProgressBar::new(job.progress()).show_percentage().animate(true));
                return;
            }
            let Some(doc) = cx.doc else { return };
            if self.outcome.is_none() {
                return;
            }
            let busy = self.dialog.is_some() || self.writing.is_some();
            ui.add_enabled_ui(!busy, |ui| {
                ui.menu_button(RichText::new(format!("{}  Exporter…", icons::FLOPPY_DISK)).size(14.0), |ui| {
                    if ui
                        .button(format!("{}  Tout, dans un fichier", icons::FLOPPY_DISK))
                        .on_hover_text("Un seul .litematic avec toutes les régions Region_001…")
                        .clicked()
                    {
                        let name = format!("{}_survie.litematic", stem(&doc.path));
                        self.dialog = Some((ExportKind::All, dialogs::save_schematic(&cx.ctx, name)));
                        ui.close();
                    }
                    let sel: Vec<usize> = self.selected.iter().copied().collect();
                    let shown = format!("{}  Les {} régions affichées", icons::SELECTION_ALL, sel.len());
                    if ui
                        .add_enabled(!sel.is_empty(), egui::Button::new(shown))
                        .on_disabled_hover_text("Affiche d'abord des régions (clic ou case dans la liste)")
                        .clicked()
                    {
                        let name = format!("{}_regions.litematic", stem(&doc.path));
                        self.dialog = Some((ExportKind::Selection(sel), dialogs::save_schematic(&cx.ctx, name)));
                        ui.close();
                    }
                    if ui.button(format!("{}  Un fichier par région", icons::FILES)).clicked() {
                        self.dialog = Some((ExportKind::PerRegion, dialogs::pick_folder(&cx.ctx)));
                        ui.close();
                    }
                });
            });
            if busy {
                ui.spinner();
            }
        });
    }

    fn params_ui(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        theme::section_title(ui, icons::PACKAGE, "Capacité par étape");
        theme::card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (slots, label, tip) in PRESETS {
                    if ui.selectable_label(self.capacity == slots, label).on_hover_text(tip).clicked() {
                        self.capacity = slots;
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.capacity).range(2..=1_000_000).speed(9.0).suffix(" slots"));
                ui.label(
                    RichText::new(format!("≈ {:.1} shulker boxes", self.capacity as f32 / 27.0))
                        .color(color::TEXT_DIM)
                        .size(12.5),
                );
            });
        });
        ui.add_space(8.0);
        theme::section_title(ui, icons::BOUNDING_BOX, "Forme des régions");
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(!self.floors, format!("{}  Secteurs, à pied", icons::FOOTPRINTS))
                    .on_hover_text(
                        "Chaque région est un morceau de la carte, du sol jusqu'en haut : tout est accessible à pied \
                         pendant la construction (recommandé).",
                    )
                    .clicked()
                {
                    self.floors = false;
                }
                if ui
                    .selectable_label(self.floors, format!("{}  Étages", icons::STACK_SIMPLE))
                    .on_hover_text("Chaque région est une couche horizontale, qui peut couvrir toute la carte.")
                    .clicked()
                {
                    self.floors = true;
                }
            });
        });
        ui.add_space(8.0);
        egui::CollapsingHeader::new(
            RichText::new(format!("{}  Options", icons::SLIDERS_HORIZONTAL)).color(color::TEXT_DIM),
        )
        .default_open(false)
        .show(ui, |ui| {
            ui.checkbox(&mut self.limit_span, "Limiter l'étendue horizontale").on_hover_text(
                "Évite les régions trop étalées (moins de trajets), au prix de quelques régions en plus.",
            );
            ui.add_enabled_ui(self.limit_span, |ui| {
                ui.add(egui::Slider::new(&mut self.max_span, 8..=512).suffix(" blocs").logarithmic(true));
            });
            ui.checkbox(&mut self.fluids_as_buckets, "Compter l'eau et la lave en seaux").on_hover_text(
                "Par défaut, les fluides sont ignorés (sources infinies). En seaux, chaque source prend un slot.",
            );
        });
        if cx.doc.is_some_and(|d| d.preview.is_some()) {
            ui.label(
                RichText::new("Le découpage porte sur la schematic, pas sur l'aperçu affiché.")
                    .color(color::WARNING)
                    .size(12.5),
            );
        }
    }

    fn results_ui(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(o) = &self.outcome else {
            ui.label(
                RichText::new(
                    "Chaque région est une boîte qui ne chevauche aucune autre, et qui tient dans la capacité choisie. \
                     L'ordre des régions est l'ordre de construction : on ne construit jamais au-dessus d'une région pas encore faite.",
                )
                .color(color::TEXT_FAINT)
                .size(12.5),
            );
            return;
        };
        if cx.doc.is_some_and(|d| d.revision != o.revision) {
            ui.horizontal(|ui| {
                ui.label(theme::icon(icons::WARNING, 16.0).color(color::WARNING));
                ui.label(
                    RichText::new("La schematic a changé depuis ce découpage : relance-le.").color(color::WARNING),
                );
            });
        }
        let r = &o.result;
        let total: u64 = r.regions.iter().map(|x| u64::from(x.slots)).sum();
        let fill = total as f32 / (r.regions.len().max(1) as f32 * r.capacity as f32);
        ui.horizontal(|ui| {
            stat(ui, &r.regions.len().to_string(), "régions", None);
            stat(
                ui,
                &r.lower_bound.to_string(),
                "minimum",
                Some("Aucun découpage ne peut faire moins : ceil(slots totaux / capacité)."),
            );
            stat(ui, &format!("{:.0} %", fill * 100.0), "remplissage", None);
        });
        ui.add_space(4.0);
        let (glyph, c, text) = if o.verify.ok {
            (
                icons::CHECK_CIRCLE,
                color::ACCENT,
                format!("Reconstruction exacte vérifiée ({:.2} s)", o.elapsed.as_secs_f32()),
            )
        } else {
            (icons::WARNING, color::ERROR, format!("Vérification échouée : {}", o.verify.errors.join(" ; ")))
        };
        ui.horizontal(|ui| {
            ui.label(theme::icon(glyph, 15.0).color(c));
            ui.label(RichText::new(text).color(c).size(12.5));
        });

        // Region list
        ui.add_space(10.0);
        theme::section_title(ui, icons::LIST_BULLETS, "Régions, dans l'ordre de construction");
        let islands: usize = r.regions.iter().map(|x| x.islands.len()).sum();
        if islands > 0 {
            ui.label(
                RichText::new(format!(
                    "{}  {islands} îlot{} flottant{} (encadrés en orange) : des blocs qui ne touchent ni le sol ni une \
                     région déjà construite, il faudra un échafaudage.",
                    icons::WARNING,
                    if islands > 1 { "s" } else { "" },
                    if islands > 1 { "s" } else { "" },
                ))
                .color(color::WARNING)
                .size(12.0),
            );
        }
        ui.horizontal(|ui| {
            let all = self.selected.is_empty();
            if ui.add_enabled(!all, egui::Button::new(format!("{}  Tout afficher", icons::EYE)).small()).clicked() {
                select(&mut self.selected, &mut self.reframe, BTreeSet::new());
            }
            ui.checkbox(&mut self.show_boxes, "Contours");
            ui.label(
                RichText::new("Clic : cette région seule · case : en ajouter").color(color::TEXT_FAINT).size(11.5),
            );
        });
        ui.add_space(2.0);
        let modifiers = ui.input(|i| i.modifiers);
        let mut solo = None;
        let mut checked = None;
        for (i, reg) in r.regions.iter().enumerate() {
            let selected = self.selected.contains(&i);
            let frame = egui::Frame::new()
                .fill(if selected { color::CARD_HOVER } else { color::CARD })
                .stroke(egui::Stroke::new(1.0, if selected { color::ACCENT } else { color::BORDER }))
                .corner_radius(8)
                .inner_margin(egui::Margin { left: 6, right: 10, top: 4, bottom: 5 });
            let mut row_click = false;
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let mut on = selected;
                    if ui.checkbox(&mut on, "").on_hover_text("Ajouter à / retirer de l'affichage").changed() {
                        checked = Some(i);
                    }
                    // The rest of the row is one click target, laid out under
                    // its own response so it never covers the checkbox.
                    let rest = ui.scope_builder(egui::UiBuilder::new().sense(Sense::click()), |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 5.0, egui::Color32::from(region_color(i)));
                            ui.label(RichText::new(&reg.name).strong().monospace().size(12.5));
                            let d = reg.bounds.size();
                            ui.label(
                                RichText::new(format!("{}×{}×{}", d.x, d.y, d.z)).color(color::TEXT_DIM).size(11.5),
                            );
                            if !reg.islands.is_empty() {
                                ui.label(theme::icon(icons::WARNING, 13.0).color(color::WARNING)).on_hover_text(
                                    format!(
                                        "{} îlot{} flottant{} : échafaudage nécessaire",
                                        reg.islands.len(),
                                        if reg.islands.len() > 1 { "s" } else { "" },
                                        if reg.islands.len() > 1 { "s" } else { "" }
                                    ),
                                );
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} / {}",
                                        format_count(u64::from(reg.slots)),
                                        format_count(u64::from(r.capacity))
                                    ))
                                    .monospace()
                                    .size(11.5),
                                );
                            });
                        });
                    });
                    row_click = rest
                        .response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!(
                            "{} blocs · clic : n'afficher que cette région",
                            format_count(reg.blocks.len() as u64)
                        ))
                        .clicked();
                });
                {
                    let ratio = reg.slots as f32 / r.capacity as f32;
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 3.0), Sense::hover());
                    ui.painter().rect_filled(rect, 1.5, color::BORDER);
                    let mut fill = rect;
                    fill.set_width(rect.width() * ratio.clamp(0.0, 1.0));
                    ui.painter().rect_filled(fill, 1.5, theme::usage_color(ratio));
                }
            });
            if row_click && checked.is_none() {
                solo = Some(i);
            }
            ui.add_space(2.0);
        }
        if let Some(i) = checked {
            let mut next = self.selected.clone();
            if modifiers.shift
                && let Some(a) = self.anchor
            {
                next.extend(a.min(i)..=a.max(i));
            } else if !next.remove(&i) {
                next.insert(i);
            }
            self.anchor = Some(i);
            select(&mut self.selected, &mut self.reframe, next);
        } else if let Some(i) = solo {
            // Clicking the region shown alone shows everything again.
            let next = if self.selected.len() == 1 && self.selected.contains(&i) {
                BTreeSet::new()
            } else {
                BTreeSet::from([i])
            };
            self.anchor = Some(i);
            select(&mut self.selected, &mut self.reframe, next);
        }

        // Materials of the selection
        if !self.selected.is_empty() {
            ui.add_space(10.0);
            let lines = merged_materials(r, &self.selected);
            let slots: u64 = lines.iter().map(MaterialLine::slots).sum();
            let title = if self.selected.len() == 1 {
                format!("Matériaux · {}", r.regions[*self.selected.first().expect("non-empty")].name)
            } else {
                format!("Matériaux · {} régions", self.selected.len())
            };
            theme::section_title(ui, icons::PACKAGE, &title);
            theme::card(ui, |ui| {
                theme::kv(ui, "Slots", format_count(slots));
                theme::kv(ui, "Shulker boxes", format!("{:.1}", slots as f32 / 27.0));
                if ui.button(format!("{}  Copier la liste", icons::EXPORT)).clicked() {
                    ui.ctx().copy_text(material_list_text(&title, &lines));
                    cx.notify(Level::Info, "Liste des matériaux copiée");
                }
                ui.add_space(4.0);
                egui::Grid::new("materials").num_columns(3).striped(true).spacing(Vec2::new(10.0, 4.0)).show(
                    ui,
                    |ui| {
                        for m in &lines {
                            ui.horizontal(|ui| {
                                let icon = cx.resources.icons.get(&IconKey::Item(m.item_id.clone()));
                                theme::block_icon(ui, icon.as_ref(), [128; 3], 20.0);
                                ui.label(super::short_id(&m.item_id));
                            });
                            ui.label(format_count(m.quantity)).on_hover_text(stacks_text(m));
                            ui.label(RichText::new(format!("{} slots", m.slots())).color(color::TEXT_DIM));
                            ui.end_row();
                        }
                    },
                );
            });
        }
    }
}

/// Show only `regions` (all when empty) and frame them.
fn select(selected: &mut BTreeSet<usize>, reframe: &mut bool, regions: BTreeSet<usize>) {
    if regions != *selected {
        *selected = regions;
        *reframe = true;
    }
}

/// Materials of several regions added up (slots recomputed on the totals).
fn merged_materials(r: &SplitResult, selected: &BTreeSet<usize>) -> Vec<MaterialLine> {
    let mut totals: BTreeMap<&str, (u64, u32)> = BTreeMap::new();
    for &i in selected {
        for m in &r.regions[i].materials {
            let e = totals.entry(m.item_id.as_str()).or_insert((0, m.stack_size));
            e.0 += m.quantity;
        }
    }
    let mut lines: Vec<MaterialLine> = totals
        .into_iter()
        .map(|(id, (quantity, stack_size))| MaterialLine { item_id: id.to_owned(), quantity, stack_size })
        .collect();
    lines.sort_by(|a, b| b.slots().cmp(&a.slots()).then(b.quantity.cmp(&a.quantity)));
    lines
}

fn stat(ui: &mut egui::Ui, value: &str, label: &str, tip: Option<&str>) {
    let r = egui::Frame::new()
        .fill(color::CARD)
        .stroke(egui::Stroke::new(1.0, color::BORDER))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(value).size(19.0).strong());
                ui.label(RichText::new(label).color(color::TEXT_DIM).size(11.5));
            });
        })
        .response;
    if let Some(t) = tip {
        r.on_hover_text(t);
    }
}

/// Distinct colours for neighbouring region indices (golden-angle hues).
fn region_color(i: usize) -> egui::Rgba {
    let h = (i as f32 * 0.618_034).fract();
    egui::ecolor::Hsva::new(h, 0.65, 0.95, 1.0).into()
}

/// "1234" with stack 64 -> "19 stacks de 64 + 18"
fn stacks_text(m: &MaterialLine) -> String {
    let stack = u64::from(m.stack_size);
    let (full, rest) = (m.quantity / stack, m.quantity % stack);
    let shulkers = slots_for(m.quantity, m.stack_size) as f32 / 27.0;
    let base = match (full, rest) {
        (0, r) => format!("{r} (stack de {stack})"),
        (f, 0) => format!("{f} stacks de {stack}"),
        (f, r) => format!("{f} stacks de {stack} + {r}"),
    };
    format!("{base} · {shulkers:.1} shulker")
}

fn material_list_text(title: &str, materials: &[MaterialLine]) -> String {
    let mut s = format!("{title}\n");
    for m in materials {
        s.push_str(&format!("{}\t{}\t{}\n", super::short_id(&m.item_id), m.quantity, stacks_text(m)));
    }
    s
}

fn stem(path: &std::path::Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "schematic".into())
}

fn write_job(ctx: &egui::Context, kind: ExportKind, path: PathBuf, o: &Outcome) -> Job<String> {
    let (structure, result) = (o.structure.clone(), o.result.clone());
    Job::spawn("Export", ctx, move |_| {
        let all: Litematic = litestudio_split::to_litematic(&structure, &result).map_err(|e| e.to_string())?;
        let with_ext = |p: PathBuf| if p.extension().is_none() { p.with_extension("litematic") } else { p };
        let subset = |regions: Vec<litestudio_schematic::Region>, name: String| Litematic {
            version: all.version,
            sub_version: all.sub_version,
            data_version: all.data_version,
            metadata: litestudio_schematic::Metadata { name, ..all.metadata.clone() },
            regions,
        };
        let base = structure.metadata.name.clone();
        match kind {
            ExportKind::All => {
                let path = with_ext(path);
                all.write(&path).map_err(|e| e.to_string())?;
                Ok(format!("Enregistré : {}", path.display()))
            }
            ExportKind::Selection(indices) => {
                let path = with_ext(path);
                let regions = indices.iter().filter_map(|&i| all.regions.get(i).cloned()).collect();
                subset(regions, format!("{base} ({} régions)", indices.len()))
                    .write(&path)
                    .map_err(|e| e.to_string())?;
                Ok(format!("{} régions enregistrées : {}", indices.len(), path.display()))
            }
            ExportKind::PerRegion => {
                for region in &all.regions {
                    let file = path.join(format!("{}.litematic", region.name));
                    subset(vec![region.clone()], format!("{base} - {}", region.name))
                        .write(&file)
                        .map_err(|e| e.to_string())?;
                }
                Ok(format!("{} fichiers enregistrés dans {}", all.regions.len(), path.display()))
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merged_materials_recompute_slots() {
        let region = |q| litestudio_split::SplitRegion {
            name: String::new(),
            bounds: BlockBox::new(glam::IVec3::ZERO, glam::IVec3::ONE),
            content: None,
            islands: vec![],
            blocks: vec![],
            slots: 1,
            materials: vec![MaterialLine { item_id: "minecraft:stone".into(), quantity: q, stack_size: 64 }],
        };
        let r = SplitResult {
            regions: vec![region(32), region(32)],
            capacity: 10,
            total_slots_merged: 1,
            lower_bound: 1,
            fill_target: 0.95,
            tried: vec![],
        };
        let m = merged_materials(&r, &BTreeSet::from([0, 1]));
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].quantity, m[0].slots()), (64, 1), "32 + 32 stone fit in one slot");
    }
}
