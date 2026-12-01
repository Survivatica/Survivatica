//! Left column: one card per rule.

use std::collections::BTreeMap;

use eframe::egui::{self, Align, Layout, RichText, Sense, Stroke};
use litestudio_substitute::{FamilyId, FamilyRule, MaterialUsage, Note, Override, Rule, Variant, families};

use super::{Event, ReplacePage, block_icon, short};
use crate::icons;
use crate::pages::PageContext;
use crate::theme::{self, color, format_count};

/// Materials kept when a family rule is switched on.
fn default_keep(family: FamilyId) -> usize {
    match family {
        FamilyId::Wood | FamilyId::Leaves | FamilyId::Glass => 1,
        FamilyId::Stone | FamilyId::Colors => 4,
    }
}

fn family_icon(family: FamilyId) -> &'static str {
    match family {
        FamilyId::Wood => icons::AXE,
        FamilyId::Leaves => icons::LEAF,
        FamilyId::Stone => icons::WALL,
        FamilyId::Colors => icons::PALETTE,
        FamilyId::Glass => icons::CUBE_TRANSPARENT,
    }
}

/// Card with a header (switch, icon, title, impact) and a body when enabled.
fn rule_card(
    ui: &mut egui::Ui,
    glyph: &str,
    title: &str,
    description: &str,
    enabled: Option<&mut bool>,
    impact: usize,
    body: impl FnOnce(&mut egui::Ui),
) {
    let on = enabled.as_deref().copied().unwrap_or(true);
    let stroke = if on { color::ACCENT.gamma_multiply(0.35) } else { color::BORDER };
    egui::Frame::new()
        .fill(color::CARD)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(10)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(theme::icon(glyph, 20.0).color(if on { color::ACCENT } else { color::TEXT_DIM }));
                ui.label(RichText::new(title).size(15.0).strong().color(color::TEXT_STRONG));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(e) = enabled {
                        theme::toggle(ui, e);
                    }
                    if on && impact > 0 {
                        theme::badge(ui, format!("{impact} type{}", if impact > 1 { "s" } else { "" }), color::ACCENT)
                            .on_hover_text("Types de blocs remplacés par cette règle");
                    }
                });
            });
            ui.label(RichText::new(description).color(color::TEXT_DIM).size(12.5));
            if on {
                ui.add_space(8.0);
                body(ui);
            }
        });
    ui.add_space(10.0);
}

/// One-piece block chip (icon, label, count, trailing glyph). It is sized up
/// front, so wrapped rows break between chips instead of overflowing.
#[allow(clippy::too_many_arguments)]
pub(super) fn block_chip(
    ui: &mut egui::Ui,
    cx: &mut PageContext,
    colors: &super::ColorTable,
    id: &str,
    label: &str,
    count: Option<u64>,
    selected: bool,
    trailing: Option<&str>,
) -> egui::Response {
    let painter = ui.painter().clone();
    let dim = count == Some(0);
    let label_g = painter.layout_no_wrap(
        label.to_owned(),
        egui::FontId::proportional(12.5),
        if dim { color::TEXT_DIM } else { color::TEXT },
    );
    let count_g = count
        .filter(|&n| n > 0)
        .map(|n| painter.layout_no_wrap(format_count(n), egui::FontId::proportional(11.5), color::TEXT_DIM));
    let icon_font = egui::FontId::new(12.0, egui::FontFamily::Name(theme::ICON_FAMILY.into()));
    let trail_g = trailing.map(|g| {
        painter.layout_no_wrap(g.to_owned(), icon_font.clone(), if selected { color::ACCENT } else { color::TEXT_DIM })
    });
    let (pad, gap, icon) = (7.0, 5.0, 18.0);
    let mut width = pad + icon + gap + label_g.size().x + pad;
    for g in count_g.iter().chain(trail_g.iter()) {
        width += gap + g.size().x;
    }
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 26.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let (fill, stroke) = match (selected, hovered) {
            (true, _) => (color::ACCENT_DIM.gamma_multiply(0.55), color::ACCENT),
            (false, true) => (color::WIDGET_HOVER, color::WIDGET_BORDER),
            (false, false) => (color::WIDGET, color::WIDGET_BORDER),
        };
        painter.rect(rect, 8, fill, Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
        let mut x = rect.left() + pad;
        let icon_rect = egui::Rect::from_min_size(egui::pos2(x, rect.center().y - icon / 2.0), egui::vec2(icon, icon));
        if id == litestudio_substitute::AIR {
            let g = painter.layout_no_wrap(icons::TRASH.to_owned(), icon_font, color::WARNING);
            painter.galley(icon_rect.center() - g.size() / 2.0, g, color::WARNING);
        } else if let Some(tex) = super::icon(cx, id) {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(tex.id(), icon_rect, uv, egui::Color32::WHITE);
        } else {
            let [r, g, b] = colors.rgb(id);
            painter.rect_filled(icon_rect.shrink(2.0), 3, egui::Color32::from_rgb(r, g, b));
        }
        x += icon + gap;
        for g in std::iter::once(label_g).chain(count_g).chain(trail_g) {
            let w = g.size().x;
            painter.galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, color::TEXT);
            x += w + gap;
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl ReplacePage {
    pub(super) fn rules(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        theme::section_title(ui, icons::SLIDERS_HORIZONTAL, "Règles");
        ui.add_space(4.0);
        self.manual_card(ui, cx);
        self.variants_card(ui);
        for family in FamilyId::ALL {
            self.family_card(ui, cx, family);
        }
        self.rare_card(ui);
        self.history(ui, cx);
    }

    /// Edits already applied to the document, with undo.
    fn history(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        let history: Vec<String> = doc.history().map(str::to_owned).collect();
        if history.is_empty() {
            return;
        }
        ui.add_space(4.0);
        theme::section_title(ui, icons::CLOCK_COUNTER_CLOCKWISE, "Déjà appliqué");
        theme::card(ui, |ui| {
            for (i, label) in history.iter().enumerate().rev() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{}.", i + 1)).color(color::TEXT_FAINT));
                    ui.label(label);
                });
            }
            if ui.button(format!("{}  Annuler la dernière modification", icons::ARROW_U_UP_LEFT)).clicked() {
                cx.push(crate::pages::Action::Undo);
            }
        });
    }

    fn manual_card(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let impact = self.plan.changed_by(Rule::Manual);
        let present: std::collections::HashSet<&str> = self.inventory.iter().map(|(id, _)| id.as_str()).collect();
        let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut kept: Vec<&str> = Vec::new();
        for (src, o) in &self.config.overrides {
            if !present.contains(src.as_str()) {
                continue;
            }
            match o {
                Override::Replace(t) => groups.entry(t.as_str()).or_default().push(src),
                Override::Keep => kept.push(src),
            }
        }
        let mut events = Vec::new();
        let colors = &self.colors;
        rule_card(
            ui,
            icons::PENCIL_SIMPLE,
            "Remplacements manuels",
            "Tes choix : un ou plusieurs blocs remplacés par un autre, ou des blocs à ne jamais toucher. \
             Ils passent avant toutes les autres règles.",
            None,
            impact,
            |ui| {
                for (target, sources) in &groups {
                    egui::Frame::new().fill(color::PANEL).corner_radius(8).inner_margin(8).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            for s in sources {
                                if block_chip(ui, cx, colors, s, short(s), None, false, Some(icons::X))
                                    .on_hover_text("Retirer ce remplacement")
                                    .clicked()
                                {
                                    events.push(Event::ClearOverride((*s).to_owned()));
                                }
                            }
                            ui.label(theme::icon(icons::ARROW_RIGHT, 14.0).color(color::INFO));
                            let name =
                                if *target == litestudio_substitute::AIR { "rien (supprimé)" } else { short(target) };
                            block_chip(ui, cx, colors, target, name, None, true, None);
                        });
                    });
                    ui.add_space(4.0);
                }
                if !kept.is_empty() {
                    ui.label(RichText::new("Jamais remplacés").color(color::TEXT_DIM).size(12.0));
                    ui.horizontal_wrapped(|ui| {
                        for s in &kept {
                            if block_chip(ui, cx, colors, s, short(s), None, false, Some(icons::X))
                                .on_hover_text("Ne plus le protéger")
                                .clicked()
                            {
                                events.push(Event::ClearOverride((*s).to_owned()));
                            }
                        }
                    });
                    ui.add_space(4.0);
                }
                if groups.is_empty() && kept.is_empty() {
                    ui.label(
                        RichText::new(
                            "Astuce : dans la liste de droite, le crayon d'une ligne change sa cible et le sens \
                             interdit la protège.",
                        )
                        .color(color::TEXT_FAINT)
                        .size(12.0),
                    );
                }
                if ui.button(format!("{}  Ajouter un remplacement…", icons::PLUS)).clicked() {
                    events.push(Event::OpenPicker(Vec::new()));
                }
            },
        );
        self.events.extend(events);
    }

    fn variants_card(&mut self, ui: &mut egui::Ui) {
        let impact = self
            .plan
            .rows
            .iter()
            .filter(|r| r.changed() && r.steps.first().is_some_and(|s| s.0 == Rule::Variant))
            .count();
        let mut per_variant: BTreeMap<Variant, usize> = BTreeMap::new();
        for r in &self.plan.rows {
            if r.steps.first().is_some_and(|s| s.0 == Rule::Variant)
                && let Some(v) = Variant::ALL.into_iter().find(|v| short(&r.source).starts_with(v.prefix()))
            {
                *per_variant.entry(v).or_default() += 1;
            }
        }
        let mut enabled = self.config.variants.enabled;
        let variants = &mut self.config.variants.variants;
        rule_card(
            ui,
            icons::SPARKLE,
            "Variantes décoratives",
            "Les versions fissurées, moussues, écorcées… deviennent le bloc de base, avec la même forme.",
            Some(&mut enabled),
            impact,
            |ui| {
                for v in Variant::ALL {
                    let mut on = variants.contains(&v);
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut on, v.label()).changed() {
                            if on {
                                variants.insert(v);
                            } else {
                                variants.remove(&v);
                            }
                        }
                        let (from, to) = v.example();
                        ui.label(RichText::new(from).monospace().size(11.0).color(color::TEXT_FAINT));
                        ui.label(theme::icon(icons::ARROW_RIGHT, 11.0).color(color::TEXT_FAINT));
                        ui.label(RichText::new(to).monospace().size(11.0).color(color::TEXT_FAINT));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if let Some(n) = per_variant.get(&v) {
                                ui.label(
                                    RichText::new(format!("{n} type{}", if *n > 1 { "s" } else { "" }))
                                        .size(11.5)
                                        .color(color::ACCENT),
                                );
                            }
                        });
                    });
                }
            },
        );
        self.config.variants.enabled = enabled;
    }

    fn family_card(&mut self, ui: &mut egui::Ui, cx: &mut PageContext, id: FamilyId) {
        let fam = families().get(id);
        let usage = self.plan.family(id).cloned();
        let mut used: Vec<MaterialUsage> = usage.iter().flat_map(|u| u.used().cloned()).collect();
        used.sort_by(|a, b| b.blocks.cmp(&a.blocks).then(a.key.cmp(b.key)));
        let unused: Vec<MaterialUsage> =
            usage.iter().flat_map(|u| u.materials.iter().filter(|m| m.blocks == 0).cloned()).collect();
        let mut rule = self.config.family(id);
        let was_enabled = rule.enabled;
        let impact = self.plan.changed_by(Rule::Family(id));
        let mut show_all = self.show_all_materials.contains(&id);
        let colors = &self.colors;
        let description =
            if used.is_empty() { "Aucun bloc de cette famille dans la schematic." } else { fam.description };
        let mut enabled = rule.enabled;
        rule_card(ui, family_icon(id), fam.name, description, Some(&mut enabled), impact, |ui| {
            if used.is_empty() {
                return;
            }
            // Which materials to keep.
            let kept_count = used.iter().filter(|m| rule.keep.contains(m.key)).count();
            ui.horizontal(|ui| {
                ui.label(RichText::new("Matériaux à garder").strong());
                ui.label(
                    RichText::new(format!("{kept_count} / {} utilisés", used.len())).color(color::TEXT_DIM).size(12.0),
                );
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Garder les plus utilisés :").size(12.0).color(color::TEXT_DIM));
                for n in 1..=4.min(used.len().saturating_sub(1)) {
                    if ui.small_button(n.to_string()).on_hover_text(format!("Garder les {n} plus utilisés")).clicked()
                    {
                        rule.keep = used.iter().take(n).map(|m| m.key.to_owned()).collect();
                    }
                }
                if ui.small_button("Tous").on_hover_text("Garder tous les matériaux utilisés").clicked() {
                    rule.keep = used.iter().map(|m| m.key.to_owned()).collect();
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                let list: Vec<&MaterialUsage> =
                    used.iter().chain(if show_all { unused.iter() } else { [].iter() }).collect();
                for m in list {
                    let material = fam.material(m.key).expect("usage of a family material");
                    let kept = rule.keep.contains(m.key);
                    let check = kept.then_some(icons::CHECK);
                    let r = block_chip(
                        ui,
                        cx,
                        colors,
                        material.representative(),
                        &material.label,
                        Some(m.blocks),
                        kept,
                        check,
                    );
                    let r = r.on_hover_text(if kept {
                        "Gardé : cliquer pour le remplacer"
                    } else {
                        "Cliquer pour le garder"
                    });
                    if r.clicked() {
                        if kept {
                            rule.keep.remove(m.key);
                        } else {
                            rule.keep.insert(m.key.to_owned());
                        }
                    }
                }
            });
            if !unused.is_empty() {
                let text = if show_all {
                    "Masquer les matériaux absents".to_owned()
                } else {
                    format!("+ {} autres matériaux (absents de la schematic)", unused.len())
                };
                if ui.add(egui::Button::new(RichText::new(text).size(12.0).color(color::INFO)).frame(false)).clicked() {
                    show_all = !show_all;
                }
            }
            if rule.keep.is_empty() {
                ui.label(
                    RichText::new(format!("{}  Choisis au moins un matériau à garder.", icons::WARNING))
                        .color(color::WARNING),
                );
                return;
            }

            // What changes.
            let moved: Vec<&MaterialUsage> = used.iter().filter(|m| !rule.keep.contains(m.key)).collect();
            if moved.is_empty() {
                ui.label(
                    RichText::new("Tous les matériaux utilisés sont gardés : rien ne change.")
                        .color(color::TEXT_FAINT)
                        .size(12.0),
                );
                return;
            }
            ui.add_space(6.0);
            ui.label(RichText::new("Devient").strong());
            let kept: Vec<_> = fam.materials.iter().filter(|m| rule.keep.contains(m.key)).collect();
            for m in moved {
                let material = fam.material(m.key).expect("family material");
                ui.horizontal(|ui| {
                    block_icon(ui, cx, colors, material.representative(), 18.0);
                    ui.label(RichText::new(&material.label).size(12.5));
                    ui.label(RichText::new(format_count(m.blocks)).size(11.5).color(color::TEXT_DIM));
                    ui.label(theme::icon(icons::ARROW_RIGHT, 13.0).color(color::TEXT_FAINT));
                    let forced = rule.targets.get(m.key).cloned();
                    let auto =
                        m.target.and_then(|k| fam.material(k)).map(|t| t.label.clone()).unwrap_or_else(|| "—".into());
                    let current = match &forced {
                        Some(k) => fam.material(k).map(|t| t.label.clone()).unwrap_or_default(),
                        None => format!("{auto} (auto)"),
                    };
                    if let Some(t) = m.target.and_then(|k| fam.material(k)) {
                        block_icon(ui, cx, colors, t.representative(), 18.0);
                    }
                    let mut choice = forced.clone();
                    egui::ComboBox::from_id_salt(("family-target", id, m.key)).selected_text(current).show_ui(
                        ui,
                        |ui| {
                            ui.selectable_value(&mut choice, None, "Automatique (le plus ressemblant)");
                            for k in &kept {
                                ui.selectable_value(&mut choice, Some(k.key.to_owned()), &k.label);
                            }
                        },
                    );
                    if choice != forced {
                        match choice {
                            Some(k) => rule.targets.insert(m.key.to_owned(), k),
                            None => rule.targets.remove(m.key),
                        };
                    }
                });
                if m.unmatched > 0 {
                    ui.horizontal(|ui| {
                        ui.add_space(26.0);
                        ui.label(
                            RichText::new(format!(
                                "{}  {} blocs restent tels quels : aucun matériau gardé n'a leur forme",
                                icons::WARNING,
                                format_count(m.unmatched)
                            ))
                            .size(11.5)
                            .color(color::WARNING),
                        );
                    });
                }
            }
        });
        rule.enabled = enabled;
        if rule.enabled && !was_enabled && rule.keep.is_empty() {
            rule.keep = used.iter().take(default_keep(id).max(1)).map(|m| m.key.to_owned()).collect();
        }
        if show_all {
            self.show_all_materials.insert(id);
        } else {
            self.show_all_materials.remove(&id);
        }
        if rule == FamilyRule::default() {
            self.config.families.remove(&id);
        } else {
            self.config.families.insert(id, rule);
        }
    }

    fn rare_card(&mut self, ui: &mut egui::Ui) {
        let rare = self.config.rare.clone();
        let below = self.plan.rows.iter().filter(|r| r.count < rare.threshold).count();
        let replaced = self.plan.changed_by(Rule::Rare);
        let protected = self.plan.rows.iter().filter(|r| r.note == Some(Note::Protected)).count();
        let no_match = self.plan.rows.iter().filter(|r| matches!(r.note, Some(Note::NoSimilar { .. }))).count();
        let impact = replaced;
        let mut r = rare;
        let mut enabled = r.enabled;
        rule_card(
            ui,
            icons::BROOM,
            "Blocs rares",
            "Les types utilisés moins de N fois deviennent le bloc le plus ressemblant de la liste : même forme \
             (un escalier reste un escalier), même matière si possible, couleur proche.",
            Some(&mut enabled),
            impact,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label("Moins de");
                    ui.add(egui::DragValue::new(&mut r.threshold).range(1..=1_000_000).speed(4.0));
                    ui.label("blocs");
                    ui.add_space(8.0);
                    for n in [16u64, 64, 200, 500, 1000] {
                        if ui.selectable_label(r.threshold == n, n.to_string()).clicked() {
                            r.threshold = n;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Ressemblance minimale");
                    ui.add(
                        egui::Slider::new(&mut r.min_similarity, 0.4..=1.0)
                            .custom_formatter(|v, _| format!("{:.0} %", v * 100.0))
                            .step_by(0.01),
                    )
                    .on_hover_text("En dessous, le bloc rare reste tel quel (tu peux choisir sa cible à la main).");
                });
                ui.checkbox(&mut r.merge_rare, "Fusionner aussi les blocs rares entre eux").on_hover_text(
                    "Si aucun bloc courant ne convient, le bloc rare le plus utilisé absorbe les autres.",
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let stat = |ui: &mut egui::Ui, n: usize, text: &str, c: egui::Color32| {
                        ui.label(RichText::new(format!("{n} {text}")).size(12.0).color(c));
                    };
                    stat(ui, below, "sous le seuil ·", color::TEXT_DIM);
                    stat(ui, replaced, "remplacés ·", color::ACCENT);
                    stat(
                        ui,
                        no_match,
                        "sans bloc assez proche ·",
                        if no_match > 0 { color::WARNING } else { color::TEXT_DIM },
                    );
                    stat(ui, protected, "protégés", color::TEXT_DIM);
                })
                .response
                .on_hover_text(
                    "Protégés : blocs fonctionnels (coffres, redstone, fours…), plantes, torches et autres formes \
                     spéciales. Ils ne sont jamais remplacés automatiquement.",
                );
            },
        );
        r.enabled = enabled;
        self.config.rare = r;
    }
}
