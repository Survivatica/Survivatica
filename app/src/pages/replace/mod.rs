//! Replace & simplify: a full page (no 3D view) to cut down the number of
//! block types to gather in survival.
//!
//! Left: the rules (manual replacements, decorative variants, families,
//! rare blocks). Right: what every block type becomes and why, or the final
//! list to farm. Nothing changes until "Appliquer", which is one undoable
//! edit; "Aperçu 3D" shows the result first.

mod picker;
mod results;
mod rules;

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use eframe::egui::{self, Align, Layout, Margin, RichText, TextureHandle};
use litestudio_materials::{BlockCatalog, StackSizes};
use litestudio_mesh::appearance::block_color;
use litestudio_schematic::{BlockState, Structure};
use litestudio_substitute::{AIR, Config, Override, Plan, Preset, compute, preset};

use super::{Action, Page, PageContext};
use crate::document::DocView;
use crate::icons;
use crate::jobs::Job;
use crate::locator::LocateRequest;
use crate::resources::IconKey;
use crate::theme::{self, color, format_count};

use picker::Picker;

pub const PREVIEW_LABEL: &str = "Résultat du remplacement";

type ColorMap = HashMap<String, [u8; 3]>;

/// Representative colour of every block, from the textures when loaded.
#[derive(Default)]
struct ColorTable {
    /// Resource generation the table was baked for (`u64::MAX`: flat colours).
    generation: Option<u64>,
    baked: Option<Arc<ColorMap>>,
    job: Option<(u64, Job<ColorMap>)>,
}

impl ColorTable {
    fn rgb(&self, id: &str) -> [u8; 3] {
        self.baked
            .as_ref()
            .and_then(|m| m.get(id).copied())
            .unwrap_or_else(|| block_color(id.split_once(':').map_or(id, |(_, n)| n)))
    }

    /// Bake colours for the current resources if needed; true when the table changed.
    fn update(&mut self, cx: &PageContext) -> bool {
        let packs = if cx.settings.flat_colours { None } else { cx.resources.packs.clone() };
        let generation = if packs.is_some() { cx.resources.generation } else { u64::MAX };
        if let Some((g, job)) = &mut self.job
            && let Some(result) = job.poll()
        {
            let g = *g;
            self.job = None;
            // Done for this generation either way: a failure must not respawn
            // the job every frame (block names give the fallback colours).
            self.generation = Some(g);
            if let Ok(map) = result {
                self.baked = Some(Arc::new(map));
                return true;
            }
        }
        if self.generation == Some(generation) || self.job.as_ref().is_some_and(|(g, _)| *g == generation) {
            return false;
        }
        match packs {
            None => {
                self.baked = None;
                self.job = None;
                self.generation = Some(generation);
                true
            }
            Some(packs) => {
                self.job = Some((
                    generation,
                    Job::spawn("Couleurs des blocs", &cx.ctx, move |_| {
                        let states: Vec<BlockState> =
                            BlockCatalog::embedded().blocks().iter().map(|b| b.default_state()).collect();
                        let baked = litestudio_assets::bake_palette(&packs, &states);
                        Ok(states.iter().zip(&baked.blocks).map(|(s, b)| (s.id().to_owned(), b.color)).collect())
                    }),
                ));
                false
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Changes,
    Result,
}

/// Something the user asked for while drawing, applied afterwards.
enum Event {
    SetOverride(Vec<String>, Override),
    ClearOverride(String),
    OpenPicker(Vec<String>),
    /// Find these block types in the build, in the 3D view.
    Locate(String, Vec<String>),
}

pub struct ReplacePage {
    config: Config,
    plan: Plan,
    key: Option<(u64, Option<u64>, Config)>,
    inventory: Vec<(String, u64)>,
    inventory_revision: Option<u64>,
    colors: ColorTable,
    tab: Tab,
    by_target: bool,
    search: String,
    /// Name typed for a new saved preset.
    preset_name: String,
    /// Filter of the final list.
    farm_search: String,
    view: results::View,
    /// Families whose unused materials are listed too.
    show_all_materials: BTreeSet<litestudio_substitute::FamilyId>,
    picker: Option<Picker>,
    events: Vec<Event>,
}

impl Default for ReplacePage {
    fn default() -> Self {
        Self {
            config: Config::default(),
            plan: Plan::default(),
            key: None,
            inventory: Vec::new(),
            inventory_revision: None,
            colors: ColorTable::default(),
            tab: Tab::Changes,
            by_target: false,
            search: String::new(),
            preset_name: String::new(),
            farm_search: String::new(),
            view: results::View::All,
            show_all_materials: BTreeSet::new(),
            picker: None,
            events: Vec::new(),
        }
    }
}

/// `structure` with block ids replaced (`source id → new id`): same blocks,
/// every property and block entity that can be kept is kept. Returns the
/// number of blocks changed.
pub fn apply_mapping(structure: &Structure, mapping: &HashMap<String, String>) -> (Structure, usize) {
    let catalog = BlockCatalog::embedded();
    let mut s = structure.clone();
    let report = s.map_states(|st| {
        mapping.get(st.id()).map(|t| if t == AIR { BlockState::air() } else { catalog.convert(st, t) })
    });
    (s, report.changed)
}

/// Block types of a view with their number of blocks.
fn inventory(view: &DocView) -> Vec<(String, u64)> {
    let mut by_id: HashMap<&str, u64> = HashMap::new();
    for &(st, n) in view.block_counts.iter() {
        *by_id.entry(view.structure.palette[st as usize].id()).or_default() += n;
    }
    let mut v: Vec<_> = by_id.into_iter().map(|(k, n)| (k.to_owned(), n)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

pub use super::short_id as short;

/// Inventory icon when the block has an item, else a render of the block.
pub fn icon(cx: &mut PageContext, id: &str) -> Option<TextureHandle> {
    let name = short(id);
    let key = if StackSizes::embedded().known_item(name) {
        IconKey::Item(id.to_owned())
    } else {
        let state = BlockCatalog::embedded().get(id).map_or_else(|| BlockState::simple(id), |d| d.default_state());
        IconKey::Block(state)
    };
    cx.resources.icons.get(&key)
}

/// Icon (or colour swatch) of a block.
fn block_icon(ui: &mut egui::Ui, cx: &mut PageContext, colors: &ColorTable, id: &str, size: f32) -> egui::Response {
    if id == AIR {
        return ui.label(theme::icon(icons::TRASH, size * 0.8).color(color::WARNING));
    }
    let tex = icon(cx, id);
    theme::block_icon(ui, tex.as_ref(), colors.rgb(id), size)
}

impl ReplacePage {
    /// Recompute the plan when the document, colours or rules changed.
    fn refresh(&mut self, cx: &PageContext) {
        let Some(doc) = cx.doc else { return };
        if self.inventory_revision != Some(doc.revision) {
            self.inventory = inventory(&doc.view);
            self.inventory_revision = Some(doc.revision);
        }
        self.colors.update(cx);
        let key = (doc.revision, self.colors.generation, self.config.clone());
        if self.key.as_ref() != Some(&key) {
            let colors = &self.colors;
            self.plan = compute(&self.inventory, &self.config, &|id| colors.rgb(id));
            self.key = Some(key);
        }
    }

    fn apply_preset(&mut self, level: Preset) {
        let colors = &self.colors;
        self.config = preset(level, &self.inventory, &self.config, &|id| colors.rgb(id));
    }

    /// The document with the plan applied: same blocks, new ids, every
    /// property and block entity that can be kept is kept.
    fn build(&self, view: &DocView) -> (Structure, usize) {
        apply_mapping(&view.structure, &self.plan.mapping())
    }

    pub fn page(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        self.refresh(cx);
        if cx.doc.is_none() {
            return;
        }
        let busy = cx.busy;

        egui::Panel::top("replace-header")
            .frame(egui::Frame::new().fill(color::BG).inner_margin(Margin { left: 24, right: 24, top: 18, bottom: 12 }))
            .show(ui, |ui| self.header(ui, cx, busy));
        // The rules never take more than ~45 % of the page, so the list stays readable.
        let max_rules = (ui.available_width() * 0.45).clamp(340.0, 640.0);
        egui::Panel::left("replace-rules")
            .resizable(true)
            .default_size(450.0_f32.min(max_rules))
            .size_range(340.0..=max_rules)
            .frame(egui::Frame::new().fill(color::BG).inner_margin(Margin { left: 24, right: 12, top: 4, bottom: 12 }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.rules(ui, cx));
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(color::BG).inner_margin(Margin { left: 12, right: 24, top: 4, bottom: 12 }))
            .show(ui, |ui| self.results(ui, cx));

        if let Some(p) = &mut self.picker {
            let ctx = cx.ctx.clone();
            if let Some(done) = p.show(&ctx, cx, &self.colors, &self.inventory, &self.plan, &self.config) {
                self.picker = None;
                if let Some(event) = done {
                    self.events.push(event);
                }
            }
        }
        self.handle_events(cx);
    }

    fn handle_events(&mut self, cx: &mut PageContext) {
        for e in std::mem::take(&mut self.events) {
            match e {
                Event::SetOverride(sources, o) => {
                    for s in sources {
                        self.config.overrides.insert(s, o.clone());
                    }
                }
                Event::ClearOverride(s) => {
                    self.config.overrides.remove(&s);
                }
                Event::OpenPicker(sources) => self.picker = Some(Picker::new(sources)),
                Event::Locate(label, ids) => {
                    let mapping = Some(Arc::new(self.plan.mapping()));
                    cx.push(Action::Locate(LocateRequest { label, ids, mapping }));
                }
            }
        }
    }

    fn header(&mut self, ui: &mut egui::Ui, cx: &mut PageContext, busy: bool) {
        let (before, after, changed_blocks, total) =
            (self.plan.types_before, self.plan.types_after, self.plan.blocks_changed, self.plan.blocks_total);
        let issues = self.plan.rows.iter().filter(|r| results::is_issue(r)).count();
        // Narrow windows: presets go below the key figures.
        let wide = ui.available_width() >= 1250.0;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width() - 430.0).max(260.0));
                ui.horizontal(|ui| {
                    ui.label(theme::icon(super::Page::Replace.icon(), 24.0).color(color::ACCENT));
                    ui.label(RichText::new("Remplacer et simplifier").size(22.0).strong().color(color::TEXT_STRONG));
                });
                ui.label(
                    RichText::new(
                        "Moins de types de blocs différents à farmer en survie. Les blocs gardent leur forme, \
                         leur orientation et leurs données ; rien n'est modifié avant « Appliquer ».",
                    )
                    .color(color::TEXT_DIM),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let changes = changed_blocks > 0;
                ui.add_enabled_ui(changes && !busy, |ui| {
                    let label = format!("{}  Appliquer", icons::CHECK);
                    if theme::primary_button(ui, label)
                        .on_hover_text("Une seule modification, annulable avec Ctrl+Z")
                        .on_disabled_hover_text("Aucun changement à appliquer")
                        .clicked()
                        && let Some(doc) = cx.doc
                    {
                        let (structure, changed) = self.build(&doc.view);
                        let label = format!(
                            "Simplification : {before} types ramenés à {after} ({} blocs)",
                            format_count(changed as u64)
                        );
                        if doc.preview.is_some() {
                            cx.push(Action::Preview(None));
                        }
                        cx.push(Action::Edit { label, structure: Arc::new(structure) });
                        cx.notify(
                            crate::notifications::Level::Success,
                            format!(
                                "{after} types de blocs au lieu de {before}. Ctrl+Z pour annuler, Ctrl+S pour exporter."
                            ),
                        );
                    }
                    let b = egui::Button::new(format!("{}  Aperçu 3D", icons::CUBE)).min_size(egui::vec2(0.0, 34.0));
                    if ui.add(b).on_hover_text("Voir le résultat dans la vue 3D avant d'appliquer").clicked()
                        && let Some(doc) = cx.doc
                    {
                        let (structure, _) = self.build(&doc.view);
                        cx.push(Action::Preview(Some((PREVIEW_LABEL.to_owned(), Arc::new(structure)))));
                        cx.push(Action::Navigate(Page::Inspect));
                    }
                    let b = egui::Button::new(format!("{}  Où sont-ils ?", icons::EYE)).min_size(egui::vec2(0.0, 34.0));
                    if ui
                        .add(b)
                        .on_hover_text("Trouver les blocs qui vont changer dans le build, zone par zone")
                        .clicked()
                    {
                        let ids: Vec<String> =
                            self.plan.rows.iter().filter(|r| r.changed()).map(|r| r.source.clone()).collect();
                        let label = format!("Blocs à remplacer ({} types)", ids.len());
                        self.events.push(Event::Locate(label, ids));
                    }
                });
            });
        });
        ui.add_space(12.0);

        ui.horizontal(|ui| {
            let removed = before.saturating_sub(after);
            let pct = if before > 0 { removed as f32 / before as f32 * 100.0 } else { 0.0 };
            kpi(ui, icons::CUBE, "Types de blocs à farmer", |ui| {
                ui.label(RichText::new(before.to_string()).size(22.0).color(color::TEXT_DIM));
                ui.label(theme::icon(icons::ARROW_RIGHT, 16.0).color(color::TEXT_FAINT));
                ui.label(RichText::new(after.to_string()).size(22.0).strong().color(color::TEXT_STRONG));
                if removed > 0 {
                    theme::badge(ui, format!("−{removed}  (−{pct:.0} %)"), color::ACCENT);
                }
            });
            let share = if total > 0 { changed_blocks as f32 / total as f32 } else { 0.0 };
            kpi(ui, icons::SWAP, "Blocs remplacés", |ui| {
                ui.label(RichText::new(format_count(changed_blocks)).size(22.0).strong().color(color::TEXT_STRONG));
                ui.label(RichText::new(format!("{:.1} % du total", share * 100.0)).color(color::TEXT_DIM));
            });
            kpi(ui, icons::WARNING_CIRCLE, "À vérifier", |ui| {
                let c = if issues > 0 { color::WARNING } else { color::TEXT_DIM };
                ui.label(RichText::new(issues.to_string()).size(22.0).strong().color(c));
                ui.label(RichText::new("types sans remplaçant").color(color::TEXT_DIM));
            });

            if wide {
                ui.add_space(12.0);
                ui.vertical(|ui| self.presets(ui, cx));
            }
        });
        if !wide {
            ui.add_space(8.0);
            self.presets(ui, cx);
        }
    }

    fn presets(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        ui.label(RichText::new("PRÉRÉGLAGES").size(11.5).color(color::TEXT_DIM).strong());
        ui.horizontal(|ui| {
            for level in Preset::ALL {
                if ui.button(level.label()).on_hover_text(level.description()).clicked() {
                    self.apply_preset(level);
                }
            }
            self.my_presets(ui, cx);
            let any = self.config != Config::default();
            if ui
                .add_enabled(any, egui::Button::new(format!("{}  Tout réinitialiser", icons::ARROW_COUNTER_CLOCKWISE)))
                .on_hover_text("Désactive toutes les règles et oublie les choix manuels")
                .clicked()
            {
                self.config = Config::default();
            }
            if self.colors.job.is_some() {
                ui.spinner();
                ui.label(RichText::new("Calcul des couleurs des textures…").color(color::TEXT_FAINT).size(12.0));
            }
        });
    }
}

impl ReplacePage {
    /// Rules saved under a name, to reuse on other schematics.
    fn my_presets(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let saved = &mut cx.settings.replace_presets;
        let label = format!("{}  Mes réglages ({})", icons::FLOPPY_DISK, saved.len());
        ui.menu_button(label, |ui| {
            ui.set_min_width(300.0);
            if saved.is_empty() {
                ui.label(
                    RichText::new("Enregistre les règles actuelles pour les réappliquer sur une autre schematic.")
                        .color(color::TEXT_FAINT)
                        .size(12.0),
                );
            }
            let mut remove = None;
            for (i, (name, config)) in saved.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.button(name).on_hover_text("Appliquer ces règles").clicked() {
                        self.config = config.clone();
                        ui.close();
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new(theme::icon(icons::TRASH, 13.0).color(color::ERROR)).frame(false))
                            .on_hover_text("Supprimer ce réglage")
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                });
            }
            if let Some(i) = remove {
                saved.remove(i);
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.preset_name).hint_text("Nom…").desired_width(170.0));
                let name = self.preset_name.trim().to_owned();
                if ui
                    .add_enabled(!name.is_empty(), egui::Button::new(format!("{}  Enregistrer", icons::PLUS)))
                    .on_hover_text("Enregistre les règles actuelles (remplace un réglage du même nom)")
                    .clicked()
                {
                    match saved.iter_mut().find(|(n, _)| *n == name) {
                        Some((_, c)) => *c = self.config.clone(),
                        None => saved.push((name, self.config.clone())),
                    }
                    self.preset_name.clear();
                }
            });
        })
        .response
        .on_hover_text("Enregistrer ou réappliquer tes propres règles");
    }
}

/// A key figure in a card.
fn kpi(ui: &mut egui::Ui, glyph: &str, title: &str, value: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(color::CARD)
        .stroke(egui::Stroke::new(1.0, color::BORDER))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_min_width(210.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(theme::icon(glyph, 13.0).color(color::TEXT_DIM));
                    ui.label(RichText::new(title.to_uppercase()).size(11.0).color(color::TEXT_DIM).strong());
                });
                ui.horizontal(value);
            });
        });
}

/// Hooks for the offscreen UI snapshot test.
#[cfg(test)]
impl ReplacePage {
    pub fn colors_busy_for_test(&self) -> bool {
        self.colors.job.is_some() || self.colors.generation.is_none()
    }

    pub fn preset_for_test(&mut self, level: Preset) {
        self.apply_preset(level);
    }

    pub fn show_result_for_test(&mut self, result: bool, by_target: bool) {
        self.tab = if result { Tab::Result } else { Tab::Changes };
        self.by_target = by_target;
    }

    pub fn configure_for_test(&mut self, f: impl FnOnce(&mut Config)) {
        f(&mut self.config);
    }

    pub fn open_picker_for_test(&mut self, sources: Vec<String>) {
        self.picker = Some(Picker::new(sources));
    }

    pub fn show_all_materials_for_test(&mut self) {
        self.show_all_materials = litestudio_substitute::FamilyId::ALL.into_iter().collect();
    }

    pub fn close_picker_for_test(&mut self) {
        self.picker = None;
    }
}
