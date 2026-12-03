//! Right column: what each block type becomes (and why), or the final list.

use eframe::egui::{self, Align, Color32, Layout, RichText, Sense, Stroke};
use litestudio_materials::StackSizes;
use litestudio_substitute::{AIR, FamilyId, Note, Override, Row, Rule, families, suggestions};

use super::{ColorTable, Event, ReplacePage, Tab, block_icon, short};
use crate::icons;
use crate::pages::PageContext;
use crate::theme::{self, color, format_count};

/// Which part of the list is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    All,
    /// Blocks a rule (or a manual choice) already replaces.
    Done,
    /// A rule wanted to act but found no good stand-in.
    Review,
    /// Special blocks under the rare threshold (containers, redstone...).
    Special,
}
const VARIANT: Color32 = Color32::from_rgb(0xc0, 0x84, 0xfc);
const RARE: Color32 = Color32::from_rgb(0xfb, 0x92, 0x3c);

fn rule_style(rule: Rule) -> (&'static str, Color32) {
    match rule {
        Rule::Manual => ("Manuel", color::INFO),
        Rule::Variant => ("Variante", VARIANT),
        Rule::Family(f) => (families().get(f).name, color::ACCENT),
        Rule::Rare => ("Rare", RARE),
    }
}

fn family_name(f: FamilyId) -> &'static str {
    families().get(f).name
}

/// Unchanged although a rule wanted to act (or a rare special block no rule
/// may touch): worth a look.
pub fn is_issue(r: &Row) -> bool {
    !r.changed() && matches!(r.note, Some(Note::NoEquivalent(_)) | Some(Note::NoSimilar { .. }) | Some(Note::Protected))
}

fn explain(r: &Row) -> String {
    let mut lines = vec![format!("{} : {} blocs", short(&r.source), format_count(r.count))];
    for (rule, target) in &r.steps {
        let what = match rule {
            Rule::Manual => "choix manuel",
            Rule::Variant => "variante ramenée au bloc de base",
            Rule::Family(_) => "famille",
            Rule::Rare => "bloc rare, remplacé par le plus ressemblant",
        };
        let name = if target == AIR { "rien (supprimé)" } else { short(target) };
        lines.push(format!(
            "  devient {name}  ({what}{})",
            if let Rule::Family(f) = rule { format!(" {}", family_name(*f)) } else { String::new() }
        ));
    }
    if r.target.is_some() {
        lines.push("Orientation, propriétés et données du bloc conservées.".into());
    } else if r.note == Some(Note::Kept) {
        lines.push("  gardé tel quel (choix manuel)".into());
    }
    lines.join("\n")
}

/// Fixed-width cell with an icon, a name and a count.
fn block_cell(
    ui: &mut egui::Ui,
    cx: &mut PageContext,
    colors: &ColorTable,
    id: &str,
    count: Option<u64>,
    width: f32,
    strong: bool,
) {
    ui.allocate_ui_with_layout(egui::vec2(width, 24.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.x = 6.0;
        block_icon(ui, cx, colors, id, 22.0);
        let name = if id == AIR { "rien (supprimé)" } else { short(id) };
        let text = RichText::new(name).size(13.0);
        ui.add(egui::Label::new(if strong { text.strong().color(color::TEXT_STRONG) } else { text }).truncate());
        if let Some(n) = count {
            ui.label(RichText::new(format_count(n)).size(11.5).color(color::TEXT_DIM));
        }
    });
}

fn icon_button(ui: &mut egui::Ui, glyph: &str, tooltip: &str) -> bool {
    ui.add(
        egui::Button::new(theme::icon(glyph, 15.0).color(color::TEXT_DIM))
            .frame(false)
            .min_size(egui::vec2(22.0, 22.0)),
    )
    .on_hover_text(tooltip)
    .clicked()
}

impl ReplacePage {
    pub(super) fn results(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let changed = self.plan.rows.iter().filter(|r| r.changed()).count();
        let finals = self.plan.types_after;
        ui.horizontal(|ui| {
            for (tab, glyph, label) in [
                (Tab::Changes, icons::SWAP, format!("Changements  {changed}")),
                (Tab::Result, icons::LIST_CHECKS, format!("Liste à farmer  {finals}")),
            ] {
                let selected = self.tab == tab;
                let text = RichText::new(format!("{glyph}  {label}")).size(14.0);
                let b = egui::Button::new(if selected {
                    text.color(color::TEXT_STRONG).strong()
                } else {
                    text.color(color::TEXT_DIM)
                })
                .fill(if selected { color::CARD } else { Color32::TRANSPARENT })
                .stroke(if selected { Stroke::new(1.0, color::BORDER) } else { Stroke::NONE })
                .min_size(egui::vec2(0.0, 32.0));
                if ui.add(b).clicked() {
                    self.tab = tab;
                }
            }
        });
        ui.add_space(6.0);
        match self.tab {
            Tab::Changes => self.changes(ui, cx),
            Tab::Result => self.final_list(ui, cx),
        }
    }

    fn changes(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        // Search and grouping, then the rule filters: two lines so nothing
        // overlaps in a narrow window.
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .id(crate::pages::search_id())
                    .hint_text(format!("{}  Filtrer par nom…", icons::MAGNIFYING_GLASS))
                    .desired_width(200.0),
            );
            ui.add_space(8.0);
            ui.label(RichText::new("Grouper :").size(12.0).color(color::TEXT_DIM));
            if ui.selectable_label(!self.by_target, "par bloc d'origine").clicked() {
                self.by_target = false;
            }
            if ui
                .selectable_label(self.by_target, "par bloc final")
                .on_hover_text("Regrouper par ce que les blocs deviennent")
                .clicked()
            {
                self.by_target = true;
            }
        });
        let needle = self.search.to_lowercase();
        let visible = |r: &Row| needle.is_empty() || r.source.contains(&needle) || r.result().contains(&needle);
        // Settled: replaced, or kept on purpose ("ne pas remplacer").
        let rows: Vec<usize> = (0..self.plan.rows.len())
            .filter(|&i| {
                let r = &self.plan.rows[i];
                (r.changed() || r.note == Some(Note::Kept)) && visible(r)
            })
            .collect();
        let min_count = if self.config.rare.enabled { self.config.rare.threshold } else { 0 };
        let issues: Vec<usize> = (0..self.plan.rows.len())
            .filter(|&i| {
                is_issue(&self.plan.rows[i]) && (needle.is_empty() || self.plan.rows[i].source.contains(&needle))
            })
            .collect();
        // Special blocks (containers, redstone, plants...) apart: no automatic stand-in applies.
        let (special, issues): (Vec<usize>, Vec<usize>) =
            issues.into_iter().partition(|&i| self.plan.rows[i].note == Some(Note::Protected));

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Afficher :").size(12.0).color(color::TEXT_DIM));
            let total = rows.len() + issues.len() + special.len();
            for (view, label, n) in [
                (View::All, "Tout", total),
                (View::Done, "Déjà réglés", rows.len()),
                (View::Review, "À vérifier", issues.len()),
                (View::Special, "Blocs spéciaux", special.len()),
            ] {
                let text = RichText::new(format!("{label}  {n}"));
                let text = if view == View::Review && n > 0 { text.color(color::WARNING) } else { text };
                if ui.selectable_label(self.view == view, text).clicked() {
                    self.view = view;
                }
            }
        });
        ui.add_space(6.0);
        let view = self.view;
        let show_done = matches!(view, View::All | View::Done);

        let mut events = Vec::new();
        let colors = &self.colors;
        let plan = &self.plan;
        let overrides = &self.config.overrides;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // "À vérifier" / "Blocs spéciaux" alone skip the settled rows.
            if show_done && rows.is_empty() {
                if view == View::All && issues.is_empty() && special.is_empty() {
                    empty_state(ui, self.config.any_rule() || !overrides.is_empty());
                }
            } else if show_done && self.by_target {
                for (target, total, members) in plan.result() {
                    let members: Vec<usize> = members.into_iter().filter(|i| rows.contains(i)).collect();
                    if members.is_empty() {
                        continue;
                    }
                    target_header(ui, cx, colors, &target, total, members.len());
                    for i in members {
                        change_row(
                            ui,
                            cx,
                            colors,
                            &plan.rows[i],
                            overrides.contains_key(&plan.rows[i].source),
                            false,
                            &mut events,
                        );
                    }
                    ui.add_space(8.0);
                }
            } else if show_done {
                for &i in &rows {
                    change_row(
                        ui,
                        cx,
                        colors,
                        &plan.rows[i],
                        overrides.contains_key(&plan.rows[i].source),
                        true,
                        &mut events,
                    );
                }
            }
            // Delete targets sit outside `result()`: list them too when grouping.
            if self.by_target && show_done {
                let removed: Vec<usize> =
                    rows.iter().copied().filter(|&i| plan.rows[i].target.as_deref() == Some(AIR)).collect();
                if !removed.is_empty() {
                    target_header(ui, cx, colors, AIR, 0, removed.len());
                    for i in removed {
                        change_row(ui, cx, colors, &plan.rows[i], true, false, &mut events);
                    }
                }
            }

            if !issues.is_empty() && matches!(view, View::All | View::Review) {
                let desc = "Une règle voulait les remplacer mais n'a pas trouvé de bon candidat. Pour chacun : \
                            utiliser le bloc proposé, le garder ou le supprimer. Les boutons du titre s'appliquent \
                            à toute la liste.";
                issue_section(ui, cx, colors, plan, &issues, "À vérifier", desc, true, min_count, &mut events);
            }
            if !special.is_empty() && matches!(view, View::All | View::Special) {
                let desc = "Utilisés moins de fois que le seuil, mais fonctionnels ou de forme spéciale (coffres, \
                            redstone, rails, plantes, torches…) : jamais remplacés automatiquement. Pour chacun : \
                            utiliser le bloc proposé, le garder ou le supprimer.";
                issue_section(
                    ui,
                    cx,
                    colors,
                    plan,
                    &special,
                    "Blocs spéciaux sous le seuil",
                    desc,
                    false,
                    min_count,
                    &mut events,
                );
            }
        });
        self.events.extend(events);
    }

    fn final_list(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let all = self.plan.result();
        let stacks = StackSizes::embedded();
        let slots: u64 = all.iter().map(|(id, n, _)| n.div_ceil(u64::from(stacks.get_max_stack_size(id).max(1)))).sum();
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.farm_search)
                    .id(crate::pages::search_id())
                    .hint_text(format!("{}  Filtrer par nom…", icons::MAGNIFYING_GLASS))
                    .desired_width(200.0),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!(
                    "{} types · {} blocs · ≈ {} stacks, {} shulkers",
                    all.len(),
                    format_count(all.iter().map(|r| r.1).sum()),
                    format_count(slots),
                    format_count(slots.div_ceil(27))
                ))
                .color(color::TEXT_DIM),
            );
        });
        ui.add_space(6.0);
        // The search also finds a block through the types it replaces.
        let needle = self.farm_search.to_lowercase();
        let rows = &self.plan.rows;
        let result: Vec<&(String, u64, Vec<usize>)> = all
            .iter()
            .filter(|(id, _, members)| {
                needle.is_empty() || id.contains(&needle) || members.iter().any(|&i| rows[i].source.contains(&needle))
            })
            .collect();
        let colors = &self.colors;
        let mut events = Vec::new();
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, 30.0, result.len(), |ui, range| {
            for (id, n, members) in result[range].iter().copied() {
                ui.horizontal(|ui| {
                    ui.set_height(30.0);
                    let w = (ui.available_width() - 260.0).max(160.0);
                    block_cell(ui, cx, colors, id, None, w, true);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(
                            ui,
                            icons::MAP_PIN,
                            "Trouver ces blocs dans le build (ce bloc et ceux qu'il remplace)",
                        ) {
                            let ids: Vec<String> = members.iter().map(|&i| rows[i].source.clone()).collect();
                            events.push(Event::Locate(short(id).to_owned(), ids));
                        }
                        let stack = u64::from(stacks.get_max_stack_size(id).max(1));
                        ui.label(
                            RichText::new(format!("{} st.", format_count(n.div_ceil(stack))))
                                .size(12.0)
                                .color(color::TEXT_DIM),
                        );
                        ui.add_sized(
                            egui::vec2(80.0, 20.0),
                            egui::Label::new(RichText::new(format_count(*n)).strong()),
                        );
                        let merged: Vec<&Row> = members.iter().map(|&i| &rows[i]).filter(|r| r.changed()).collect();
                        if !merged.is_empty() {
                            let list: Vec<String> = merged
                                .iter()
                                .map(|r| format!("{} ({})", short(&r.source), format_count(r.count)))
                                .collect();
                            theme::badge(
                                ui,
                                format!("+{} fusionné{}", merged.len(), if merged.len() > 1 { "s" } else { "" }),
                                color::ACCENT,
                            )
                            .on_hover_text(format!("Remplace aussi :\n{}", list.join("\n")));
                        }
                    });
                });
            }
        });
        self.events.extend(events);
    }
}

/// A titled list of unresolved rows with buttons acting on all of them.
#[allow(clippy::too_many_arguments)]
fn issue_section(
    ui: &mut egui::Ui,
    cx: &mut PageContext,
    colors: &ColorTable,
    plan: &litestudio_substitute::Plan,
    rows: &[usize],
    title: &str,
    description: &str,
    nearest: bool,
    min_count: u64,
    events: &mut Vec<Event>,
) {
    ui.add_space(14.0);
    let sources = || rows.iter().map(|&i| plan.rows[i].source.clone()).collect::<Vec<_>>();
    ui.horizontal(|ui| {
        let tint = if nearest { color::WARNING } else { color::TEXT_DIM };
        ui.label(theme::icon(if nearest { icons::WARNING_CIRCLE } else { icons::PROHIBIT }, 16.0).color(tint));
        ui.label(RichText::new(format!("{title} ({})", rows.len())).strong().color(tint));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .button(format!("{}  Garder tel quel", icons::PROHIBIT))
                .on_hover_text("Ne remplacer aucun de ces blocs (ils ne seront plus signalés)")
                .clicked()
            {
                events.push(Event::SetOverride(sources(), Override::Keep));
            }
            if nearest
                && ui
                    .button(format!("{}  Tout remplacer par le proposé", icons::MAGIC_WAND))
                    .on_hover_text(
                        "Remplacer chacun par le bloc de même forme le plus ressemblant de la liste, même si la \
                         ressemblance est faible",
                    )
                    .clicked()
            {
                let pool = stand_ins(plan, min_count);
                let rgb = |id: &str| colors.rgb(id);
                for &i in rows {
                    if let Some((t, _)) = recommended(&plan.rows[i], &pool, &rgb) {
                        events.push(Event::SetOverride(vec![plan.rows[i].source.clone()], Override::Replace(t)));
                    }
                }
            }
            if ui
                .button(RichText::new(format!("{}  Tout supprimer", icons::TRASH)).color(color::ERROR))
                .on_hover_text("Retirer tous ces blocs de la schematic (annulable)")
                .clicked()
            {
                events.push(Event::SetOverride(sources(), Override::Replace(AIR.to_owned())));
            }
        });
    });
    ui.label(RichText::new(description).color(color::TEXT_DIM).size(12.0));
    ui.add_space(4.0);
    let pool = stand_ins(plan, min_count);
    let rgb = |id: &str| colors.rgb(id);
    for &i in rows {
        let r = &plan.rows[i];
        let proposed = recommended(r, &pool, &rgb)
            .map(|(id, sim)| (pool.iter().find(|(p, _)| *p == id).map_or(0, |(_, n)| *n), id, sim));
        issue_row(ui, cx, colors, r, proposed, events);
    }
}

/// Blocks a row may become: what stays in the final list, with its number of
/// blocks, minus the types under the rare threshold (they are themselves
/// to be replaced, so proposing them would only move the problem).
fn stand_ins(plan: &litestudio_substitute::Plan, min_count: u64) -> Vec<(String, u64)> {
    plan.result().into_iter().filter(|(_, n, _)| *n >= min_count).map(|(id, n, _)| (id, n)).collect()
}

/// Block proposed for an unresolved row, with its colour similarity: the
/// rare rule's nearest candidate, else the most similar block of the same
/// form in the final list.
fn recommended(r: &Row, pool: &[(String, u64)], rgb: &dyn Fn(&str) -> [u8; 3]) -> Option<(String, f32)> {
    if let Some(Note::NoSimilar { nearest: Some((id, s)) }) = &r.note
        && pool.iter().any(|(p, _)| p == id)
    {
        return Some((id.clone(), *s));
    }
    let ids = pool.iter().map(|(id, _)| id.as_str()).filter(|id| *id != r.source);
    suggestions(&r.source, ids, rgb).into_iter().next()
}

fn empty_state(ui: &mut egui::Ui, rules_on: bool) {
    ui.add_space(60.0);
    ui.vertical_centered(|ui| {
        ui.label(theme::icon(icons::MAGIC_WAND, 44.0).color(color::TEXT_FAINT));
        ui.add_space(8.0);
        if rules_on {
            ui.label(RichText::new("Aucun changement avec ces règles").size(16.0).strong());
            ui.label(RichText::new("Ajuste les seuils ou les matériaux à garder.").color(color::TEXT_DIM));
        } else {
            ui.label(RichText::new("Rien à remplacer pour l'instant").size(16.0).strong());
            ui.label(
                RichText::new("Active une règle à gauche, choisis un préréglage, ou ajoute un remplacement manuel.")
                    .color(color::TEXT_DIM),
            );
        }
    });
}

fn target_header(ui: &mut egui::Ui, cx: &mut PageContext, colors: &ColorTable, id: &str, total: u64, merged: usize) {
    ui.horizontal(|ui| {
        block_icon(ui, cx, colors, id, 24.0);
        let name = if id == AIR { "Supprimés" } else { short(id) };
        ui.label(RichText::new(name).size(14.0).strong().color(color::TEXT_STRONG));
        if total > 0 {
            ui.label(
                RichText::new(format!("{} blocs au total", format_count(total))).size(12.0).color(color::TEXT_DIM),
            );
        }
        theme::badge(ui, format!("absorbe {merged} type{}", if merged > 1 { "s" } else { "" }), color::ACCENT);
    });
}

fn change_row(
    ui: &mut egui::Ui,
    cx: &mut PageContext,
    colors: &ColorTable,
    r: &Row,
    overridden: bool,
    show_target: bool,
    events: &mut Vec<Event>,
) {
    // Grouped under their target: indented, without repeating the target.
    let indent = if show_target { 0 } else { 28 };
    let response = egui::Frame::new()
        .fill(color::CARD)
        .stroke(Stroke::new(1.0, color::BORDER))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(8, 4))
        .outer_margin(egui::Margin { left: indent, ..Default::default() })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if !show_target {
                    ui.label(theme::icon(icons::ARROW_ELBOW_DOWN_RIGHT, 14.0).color(color::TEXT_FAINT));
                }
                let right = 250.0;
                let avail = ui.available_width() - right;
                let cell = if show_target { ((avail - 30.0) / 2.0).max(120.0) } else { avail.max(160.0) };
                block_cell(ui, cx, colors, &r.source, Some(r.count), cell, false);
                if show_target {
                    ui.label(theme::icon(icons::ARROW_RIGHT, 15.0).color(color::TEXT_FAINT));
                    block_cell(ui, cx, colors, r.result(), None, cell, true);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if overridden {
                        if icon_button(ui, icons::ARROW_COUNTER_CLOCKWISE, "Revenir au choix automatique") {
                            events.push(Event::ClearOverride(r.source.clone()));
                        }
                    } else if icon_button(ui, icons::PROHIBIT, "Ne pas remplacer ce bloc") {
                        events.push(Event::SetOverride(vec![r.source.clone()], Override::Keep));
                    }
                    if icon_button(ui, icons::PENCIL_SIMPLE, "Choisir un autre bloc") {
                        events.push(Event::OpenPicker(vec![r.source.clone()]));
                    }
                    if icon_button(ui, icons::MAP_PIN, "Trouver ce bloc dans le build et comparer avant / après") {
                        let label = format!("{} devient {}", short(&r.source), short(r.result()));
                        events.push(Event::Locate(label, vec![r.source.clone()]));
                    }
                    if let Some(s) = r.similarity {
                        theme::badge(ui, format!("{:.0} %", s * 100.0), theme::similarity_color(s))
                            .on_hover_text("Ressemblance des couleurs entre le bloc d'origine et son remplaçant");
                    }
                    if r.changed() && r.result() != AIR {
                        colour_pair(ui, colors.rgb(&r.source), colors.rgb(r.result()));
                    }
                    if let Some(rule) = r.rule {
                        let (label, c) = rule_style(rule);
                        theme::badge(ui, label, c);
                    } else if r.note == Some(Note::Kept) {
                        theme::badge(ui, "Gardé", color::INFO)
                            .on_hover_text("Choix manuel : ce bloc n'est pas remplacé");
                    }
                });
            });
        })
        .response;
    response.on_hover_text(explain(r));
    ui.add_space(3.0);
}

fn issue_row(
    ui: &mut egui::Ui,
    cx: &mut PageContext,
    colors: &ColorTable,
    r: &Row,
    proposed: Option<(u64, String, f32)>,
    events: &mut Vec<Event>,
) {
    egui::Frame::new()
        .fill(color::CARD)
        .stroke(Stroke::new(1.0, color::WARNING.gamma_multiply(0.3)))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let w = (ui.available_width() * 0.3).max(150.0);
                block_cell(ui, cx, colors, &r.source, Some(r.count), w, false);
                let why = match &r.note {
                    Some(Note::NoEquivalent(f)) => {
                        format!("{} : aucun matériau gardé n'existe sous cette forme", family_name(*f))
                    }
                    Some(Note::NoSimilar { nearest: Some(_) }) => "Rare : aucun bloc assez ressemblant".to_owned(),
                    Some(Note::NoSimilar { nearest: None }) => {
                        "Rare : aucun bloc de même forme dans la liste".to_owned()
                    }
                    Some(Note::Protected) => "Bloc spécial".to_owned(),
                    _ => String::new(),
                };
                // The proposed block right after the block: what it would become.
                if let Some((count, id, s)) = &proposed
                    && proposed_button(ui, cx, colors, id, *count, *s)
                        .on_hover_text(format!(
                            "Remplacer par {} ({} blocs dans la liste finale, couleurs ressemblantes à {:.0} %)",
                            short(id),
                            format_count(*count),
                            s * 100.0
                        ))
                        .clicked()
                {
                    events.push(Event::SetOverride(vec![r.source.clone()], Override::Replace(id.clone())));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, icons::MAP_PIN, "Trouver ce bloc dans le build") {
                        events.push(Event::Locate(short(&r.source).to_owned(), vec![r.source.clone()]));
                    }
                    if icon_button(ui, icons::PENCIL_SIMPLE, "Choisir un autre bloc…") {
                        events.push(Event::OpenPicker(vec![r.source.clone()]));
                    }
                    ui.add_space(4.0);
                    let delete = ui
                        .add(
                            egui::Button::new(theme::icon(icons::TRASH, 14.0).color(color::ERROR))
                                .min_size(egui::vec2(28.0, 24.0)),
                        )
                        .on_hover_text("Supprimer ce bloc de la schematic");
                    if delete.clicked() {
                        events.push(Event::SetOverride(vec![r.source.clone()], Override::Replace(AIR.to_owned())));
                    }
                    let keep = ui
                        .add(egui::Button::new(theme::icon(icons::PROHIBIT, 14.0)).min_size(egui::vec2(28.0, 24.0)))
                        .on_hover_text("Ne pas le remplacer : garder ce bloc tel quel (il ne sera plus signalé)");
                    if keep.clicked() {
                        events.push(Event::SetOverride(vec![r.source.clone()], Override::Keep));
                    }
                    ui.add(egui::Label::new(RichText::new(why).size(12.0).color(color::TEXT_DIM)).truncate());
                });
            });
        });
    ui.add_space(3.0);
}

/// Two colour swatches, before and after, touching: the difference shows at
/// a glance.
fn colour_pair(ui: &mut egui::Ui, before: [u8; 3], after: [u8; 3]) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(30.0, 16.0), Sense::hover());
    let p = ui.painter();
    let half = rect.width() / 2.0;
    let left = egui::Rect::from_min_size(rect.min, egui::vec2(half, rect.height()));
    let right = egui::Rect::from_min_size(rect.min + egui::vec2(half, 0.0), egui::vec2(half, rect.height()));
    p.rect_filled(
        left,
        egui::CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 },
        Color32::from_rgb(before[0], before[1], before[2]),
    );
    p.rect_filled(
        right,
        egui::CornerRadius { nw: 0, sw: 0, ne: 4, se: 4 },
        Color32::from_rgb(after[0], after[1], after[2]),
    );
    p.rect_stroke(rect, 4, Stroke::new(1.0, color::BORDER), egui::StrokeKind::Inside);
    response.on_hover_text("Couleur moyenne avant (à gauche) et après (à droite)");
}

/// Clickable "use this block" chip: arrow, icon, name and similarity.
fn proposed_button(
    ui: &mut egui::Ui,
    cx: &mut PageContext,
    colors: &ColorTable,
    id: &str,
    count: u64,
    similarity: f32,
) -> egui::Response {
    let id_salt = ("proposed", id.to_owned(), ui.next_auto_id());
    let r = ui
        .scope_builder(egui::UiBuilder::new().sense(Sense::click()).id_salt(id_salt), |ui| {
            let hovered = ui.response().hovered();
            egui::Frame::new()
                .fill(if hovered { color::ACCENT_DIM } else { color::ACCENT_DIM.gamma_multiply(0.5) })
                .stroke(Stroke::new(1.0, color::ACCENT.gamma_multiply(if hovered { 0.9 } else { 0.45 })))
                .corner_radius(6)
                .inner_margin(egui::Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        ui.label(theme::icon(icons::ARROW_RIGHT, 12.0).color(color::ACCENT));
                        block_icon(ui, cx, colors, id, 18.0);
                        ui.label(RichText::new(short(id)).size(12.5).color(color::TEXT_STRONG));
                        ui.label(RichText::new(format_count(count)).size(11.5).color(color::TEXT_DIM));
                        theme::badge(ui, format!("{:.0} %", similarity * 100.0), theme::similarity_color(similarity));
                    });
                });
        })
        .response;
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}
