//! Progress: compare the full build with a capture of what is already built in
//! survival, and keep only what is left to build.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, RichText};
use glam::IVec3;
use litestudio_compare::{
    AlignmentCandidate, CompareOptions, Comparison, Mirror, PropertyFilter, Rotation, Transform, compare,
    find_alignment, remaining_structure,
};
use litestudio_schematic::{BlockBox, Litematic, Structure};

use super::{Action, PageContext};
use crate::jobs::Job;
use crate::notifications::Level;
use crate::theme::{self, color, format_count};
use crate::viewport::OverlayBox;
use crate::{dialogs, icons};

/// Wrong blocks drawn as red boxes at most (more would clutter the view).
const MAX_WRONG_BOXES: usize = 3000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Volatile,
    Exact,
    BlockOnly,
}

impl Mode {
    fn filter(self) -> PropertyFilter {
        match self {
            Mode::Volatile => PropertyFilter::IgnoreVolatile,
            Mode::Exact => PropertyFilter::Exact,
            Mode::BlockOnly => PropertyFilter::BlockOnly,
        }
    }
}

/// Inputs of a comparison, to know when to recompute.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Key {
    revision: u64,
    transform: Transform,
    mode: Mode,
}

pub struct ProgressTool {
    dialog: Option<Job<Option<PathBuf>>>,
    loading: Option<Job<(PathBuf, Arc<Structure>)>>,
    capture: Option<(PathBuf, Arc<Structure>)>,
    align_job: Option<Job<Vec<AlignmentCandidate>>>,
    candidates: Vec<AlignmentCandidate>,
    transform: Option<Transform>,
    mode: Mode,
    include_wrong: bool,
    compare_job: Option<(Key, Job<Comparison>)>,
    result: Option<(Key, Arc<Comparison>)>,
    preview: bool,
    /// Inputs (and "keep wrong blocks") of the preview last sent to the viewer.
    shown: Option<(Key, bool)>,
    /// The remaining structure being exported, taken when the dialog opened.
    export_dialog: Option<(Arc<Structure>, Job<Option<PathBuf>>)>,
    export_write: Option<Job<PathBuf>>,
}

impl Default for ProgressTool {
    fn default() -> Self {
        Self {
            dialog: None,
            loading: None,
            capture: None,
            align_job: None,
            candidates: Vec::new(),
            transform: None,
            mode: Mode::Volatile,
            include_wrong: true,
            compare_job: None,
            result: None,
            preview: false,
            shown: None,
            export_dialog: None,
            export_write: None,
        }
    }
}

impl ProgressTool {
    #[cfg(test)]
    pub fn load_capture_for_test(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.load_capture(ctx, path);
    }

    /// Load `path` as the survival capture (chosen in the dialog, or dropped
    /// on the page).
    pub fn load_capture(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.loading = Some(Job::spawn("Chargement de la capture", ctx, move |_| {
            let lit = Litematic::read(&path).map_err(|e| format!("lecture impossible : {e}"))?;
            let s = Structure::from_litematic(&lit).map_err(|e| e.to_string())?;
            Ok((path, Arc::new(s)))
        }));
    }

    #[cfg(test)]
    pub fn is_busy_for_test(&self) -> bool {
        self.dialog.is_some() || self.loading.is_some() || self.align_job.is_some() || self.compare_job.is_some()
    }

    fn options(&self) -> CompareOptions {
        CompareOptions { ignore: self.mode.filter() }
    }

    /// Inputs of the comparison the page should show now.
    fn current_key(&self, revision: u64) -> Option<Key> {
        Some(Key { revision, transform: self.transform?, mode: self.mode })
    }

    /// The comparison, only if it matches the current document, alignment
    /// and mode (an older one would act on other blocks).
    fn current(&self, revision: u64) -> Option<&Arc<Comparison>> {
        let key = self.current_key(revision)?;
        self.result.as_ref().filter(|(k, _)| *k == key).map(|(_, c)| c)
    }

    fn remaining(&self, base: &Structure, revision: u64) -> Option<Structure> {
        Some(remaining_structure(base, self.current(revision)?, self.include_wrong))
    }

    /// Called every frame whatever the page: background jobs go on.
    pub fn tick(&mut self, cx: &mut PageContext) {
        self.poll(cx);
    }

    /// Wrong blocks as red boxes, while our preview is shown.
    pub fn overlays(&self, cx: &PageContext) -> Vec<OverlayBox> {
        let Some(doc) = cx.doc else { return Vec::new() };
        let ours = doc.preview.as_ref().is_some_and(|p| p.label == PREVIEW_LABEL);
        let Some(cmp) = self.current(doc.revision).filter(|_| self.preview && ours) else { return Vec::new() };
        let base = doc.structure();
        cmp.wrong
            .iter()
            .take(MAX_WRONG_BOXES)
            .map(|&i| {
                let p = base.positions[i as usize];
                OverlayBox { bounds: BlockBox::new(p, p + IVec3::ONE), color: [1.0, 0.25, 0.2, 1.0] }
            })
            .collect()
    }

    fn poll(&mut self, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        if let Some(r) = self.dialog.as_mut().and_then(Job::poll) {
            self.dialog = None;
            if let Ok(Some(path)) = r {
                self.load_capture(&cx.ctx, path);
            }
        }
        if let Some(r) = self.loading.as_mut().and_then(Job::poll) {
            self.loading = None;
            match r {
                Ok(capture) => {
                    self.capture = Some(capture);
                    self.start_alignment(cx);
                }
                Err(e) => cx.notify(Level::Error, e),
            }
        }
        if let Some(r) = self.align_job.as_mut().and_then(Job::poll) {
            self.align_job = None;
            match r {
                Ok(c) if !c.is_empty() => {
                    self.transform = Some(c[0].transform);
                    self.candidates = c;
                }
                Ok(_) => cx.notify(Level::Error, "Impossible d'aligner la capture : aucun bloc en commun trouvé"),
                Err(e) => cx.notify(Level::Error, e),
            }
        }
        if let Some(r) = self.compare_job.as_mut().and_then(|(_, j)| j.poll()) {
            let (key, _) = self.compare_job.take().expect("polled above");
            match r {
                Ok(c) => self.result = Some((key, Arc::new(c))),
                Err(e) => cx.notify(Level::Error, e),
            }
        }
        // Recompute when the inputs changed.
        if let (Some(t), Some((_, capture))) = (self.transform, &self.capture) {
            let key = Key { revision: doc.revision, transform: t, mode: self.mode };
            let up_to_date = self.result.as_ref().is_some_and(|(k, _)| *k == key);
            let running = self.compare_job.as_ref().is_some_and(|(k, _)| *k == key);
            if !up_to_date && !running && self.compare_job.is_none() {
                let (base, capture, options) = (doc.structure().clone(), capture.clone(), self.options());
                let job = Job::spawn("Comparaison", &cx.ctx, move |_| Ok(compare(&base, &capture, &t, &options)));
                self.compare_job = Some((key, job));
            }
        }
        if let Some(r) = self.export_dialog.as_mut().and_then(|(_, j)| j.poll()) {
            let (remaining, _) = self.export_dialog.take().expect("polled above");
            if let Ok(Some(path)) = r {
                let names: Vec<String> = doc.regions.iter().map(|r| r.name.clone()).collect();
                self.export_write = Some(Job::spawn("Export du reste", &cx.ctx, move |_| {
                    crate::document::write_litematic(&remaining, &names, path, false)
                }));
            }
        }
        if let Some(r) = self.export_write.as_mut().and_then(Job::poll) {
            self.export_write = None;
            match r {
                Ok(p) => cx.notify(Level::Success, format!("Reste à construire enregistré : {}", p.display())),
                Err(e) => cx.notify(Level::Error, e),
            }
        }
    }

    fn start_alignment(&mut self, cx: &mut PageContext) {
        let (Some(doc), Some((_, capture))) = (cx.doc, &self.capture) else { return };
        let (base, capture, options) = (doc.structure().clone(), capture.clone(), self.options());
        self.candidates.clear();
        self.transform = None;
        self.result = None;
        self.align_job = Some(Job::spawn("Alignement de la capture", &cx.ctx, move |job| {
            Ok(find_alignment(&base, &capture, &options, job.cancel_flag()))
        }));
    }

    pub fn panel(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.label(
                RichText::new(
                    "Compare la schematic complète avec une capture Litematica de ce qui est déjà construit en survie, \
                     pour ne garder que ce qu'il reste à faire.",
                )
                .color(color::TEXT_DIM)
                .size(12.5),
            );
            ui.add_space(8.0);

            // 1. Capture
            theme::section_title(ui, icons::FOLDER_OPEN, "1. Capture de la survie");
            theme::card(ui, |ui| {
                match &self.capture {
                    Some((path, s)) => {
                        ui.label(RichText::new(path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()).strong());
                        ui.label(RichText::new(format!("{} blocs", format_count(s.block_count() as u64))).color(color::TEXT_DIM));
                    }
                    None => {
                        ui.label(
                            RichText::new("Sauvegarde la zone en jeu avec Litematica (même avec du terrain autour), puis charge-la ici ou glisse-dépose le fichier sur la fenêtre.")
                                .color(color::TEXT_DIM)
                                .size(12.5),
                        );
                    }
                }
                ui.horizontal(|ui| {
                    let label = if self.capture.is_some() { "Changer…" } else { "Charger la capture…" };
                    if ui.add_enabled(self.loading.is_none(), egui::Button::new(format!("{}  {label}", icons::FOLDER_OPEN))).clicked()
                        && self.dialog.is_none()
                    {
                        self.dialog = Some(dialogs::open_schematic(&cx.ctx));
                    }
                    if self.loading.is_some() {
                        ui.spinner();
                    }
                });
            });
            if self.capture.is_none() {
                return;
            }

            // 2. Alignment
            ui.add_space(10.0);
            theme::section_title(ui, icons::TARGET, "2. Alignement");
            theme::card(ui, |ui| {
                if self.align_job.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Recherche de la position de la capture…");
                    });
                    return;
                }
                if self.candidates.is_empty() {
                    if ui.button(format!("{}  Relancer l'alignement automatique", icons::ARROWS_CLOCKWISE)).clicked() {
                        self.start_alignment(cx);
                    }
                    return;
                }
                alignment_ui(ui, &self.candidates, &mut self.transform);
            });

            // 3. Result
            ui.add_space(10.0);
            theme::section_title(ui, icons::FLAG_CHECKERED, "3. Avancement");
            theme::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Comparer");
                    egui::ComboBox::from_id_salt("compare-mode")
                        .selected_text(match self.mode {
                            Mode::Volatile => "le bloc et son orientation",
                            Mode::Exact => "l'état exact",
                            Mode::BlockOnly => "le type de bloc seulement",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.mode, Mode::Volatile, "le bloc et son orientation (recommandé)")
                                .on_hover_text("Ignore ce que le jeu change tout seul : redstone alimentée, croissance, connexions…");
                            ui.selectable_value(&mut self.mode, Mode::Exact, "l'état exact");
                            ui.selectable_value(&mut self.mode, Mode::BlockOnly, "le type de bloc seulement");
                        });
                });
                let Some((key, cmp)) = &self.result else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Comparaison…");
                    });
                    return;
                };
                if Some(*key) != self.current_key(doc.revision) {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Mise à jour…").color(color::TEXT_DIM));
                    });
                }
                let s = &cmp.stats;
                ui.add_space(4.0);
                ui.label(RichText::new(format!("{:.1} % construit", s.completion)).size(22.0).strong());
                theme::meter(ui, s.completion / 100.0, color::ACCENT);
                ui.add_space(4.0);
                theme::kv(ui, "Déjà construits", format_count(s.built as u64));
                theme::kv(ui, "Reste à construire", format_count(s.remaining as u64));
                theme::kv(ui, "Blocs faux (à remplacer)", RichText::new(format_count(s.wrong as u64)).color(if s.wrong > 0 { color::ERROR } else { color::TEXT }));
                theme::kv(ui, "Blocs en trop dans la capture", format_count(s.extra as u64));
                if s.outside_capture > 0 {
                    ui.label(
                        RichText::new(format!(
                            "{} blocs restants sont hors de la zone capturée : ils sont peut-être déjà construits.",
                            format_count(s.outside_capture as u64)
                        ))
                        .color(color::WARNING)
                        .size(12.0),
                    );
                }
                ui.checkbox(&mut self.include_wrong, "Garder les blocs faux dans le reste à construire")
                    .on_hover_text("Ils devront être cassés puis reposés correctement.");
            });

            // 4. Actions, only on a comparison of the current inputs.
            let Some(cmp) = self.current(doc.revision).cloned() else { return };
            ui.add_space(12.0);
            ui.add_enabled_ui(!cx.busy, |ui| {
                ui.toggle_value(&mut self.preview, format!("{}  Aperçu du reste à construire", icons::EYE));
            });
            if self.preview && cmp.wrong.len() > MAX_WRONG_BOXES {
                ui.label(RichText::new(format!("Les {MAX_WRONG_BOXES} premiers blocs faux sont encadrés en rouge.")).color(color::TEXT_FAINT).size(12.0));
            } else if self.preview && !cmp.wrong.is_empty() {
                ui.label(RichText::new("Les blocs faux sont encadrés en rouge.").color(color::TEXT_FAINT).size(12.0));
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(!cx.busy, |ui| {
                    if theme::primary_button(ui, format!("{}  Garder seulement le reste", icons::CHECKS))
                        .on_hover_text("Remplace la schematic par ce qu'il reste à construire (annulable). Tu peux ensuite la découper.")
                        .clicked()
                        && let Some(rest) = self.remaining(doc.structure(), doc.revision)
                    {
                        let label = format!("Retiré les blocs déjà construits ({})", format_count(cmp.stats.built as u64));
                        cx.push(Action::Edit { label, structure: Arc::new(rest) });
                        self.preview = false;
                        self.shown = None;
                    }
                });
                if ui.add_enabled(self.export_dialog.is_none() && self.export_write.is_none(), egui::Button::new(format!("{}  Exporter le reste…", icons::FLOPPY_DISK))).clicked()
                    && let Some(rest) = self.remaining(doc.structure(), doc.revision)
                {
                    let stem = doc.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    let dialog = dialogs::save_schematic(&cx.ctx, format!("{stem}_reste.litematic"));
                    self.export_dialog = Some((Arc::new(rest), dialog));
                }
            });
        });
        self.sync_preview(cx);
    }

    /// Keep the viewer's "rest to build" preview in line with the toggle and
    /// the current comparison (alignment, mode, "keep wrong blocks").
    fn sync_preview(&mut self, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        let ours = doc.preview.as_ref().is_some_and(|p| p.label == PREVIEW_LABEL);
        // Closed from the banner, or another preview took over.
        if self.shown.is_some() && !ours && !cx.busy {
            self.preview = false;
            self.shown = None;
        }
        if cx.busy {
            return;
        }
        let want = self.current_key(doc.revision).filter(|_| self.preview && self.current(doc.revision).is_some());
        match want {
            Some(key) if self.shown != Some((key, self.include_wrong)) => {
                if let Some(rest) = self.remaining(doc.structure(), doc.revision) {
                    cx.push(Action::Preview(Some((PREVIEW_LABEL.to_owned(), Arc::new(rest)))));
                    self.shown = Some((key, self.include_wrong));
                }
            }
            None if !self.preview && ours => {
                cx.push(Action::Preview(None));
                self.shown = None;
            }
            _ => {}
        }
    }
}

const PREVIEW_LABEL: &str = "reste à construire";

/// Share of the capture's blocks that land on the same block in the base.
fn share(c: &AlignmentCandidate) -> f32 {
    c.matches as f32 / c.progress_blocks.max(1) as f32
}

/// Another candidate this close to the best one makes the choice ambiguous
/// (symmetric builds).
const AMBIGUOUS: f32 = 0.75;

/// The position found, how sure it is, alternatives only when they are
/// credible, and a manual adjustment.
fn alignment_ui(ui: &mut egui::Ui, candidates: &[AlignmentCandidate], transform: &mut Option<Transform>) {
    let Some(best) = candidates.first() else { return };
    let Some(t) = transform.as_mut() else { return };
    let rivals: Vec<&AlignmentCandidate> =
        candidates.iter().skip(1).filter(|c| share(c) >= share(best) * AMBIGUOUS).collect();
    let current = candidates.iter().find(|c| c.transform == *t);
    let (glyph, tone, verdict) = match current {
        Some(c) if rivals.is_empty() && share(c) >= 0.3 => (icons::CHECK_CIRCLE, color::ACCENT, "Position trouvée"),
        Some(_) if !rivals.is_empty() => (icons::WARNING, color::WARNING, "Position à confirmer"),
        Some(_) => (icons::WARNING, color::WARNING, "Peu de blocs en commun"),
        None => (icons::PENCIL_SIMPLE, color::INFO, "Position ajustée à la main"),
    };
    ui.horizontal(|ui| {
        ui.label(theme::icon(glyph, 20.0).color(tone));
        ui.label(RichText::new(verdict).strong().size(15.0));
        if let Some(c) = current {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::badge(ui, format!("{:.0} % en commun", share(c) * 100.0), tone).on_hover_text(
                    "Part des blocs de la capture qui tombent sur le même bloc dans la schematic. Moins de 100 % \
                     est normal : la capture contient aussi le terrain autour et ce qui n'est pas encore fini.",
                );
            });
        }
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let rotation = match t.rotation {
            Rotation::R0 => "0°",
            Rotation::R90 => "90°",
            Rotation::R180 => "180°",
            Rotation::R270 => "270°",
        };
        let mirror = match t.mirror {
            Mirror::None => "sans miroir",
            Mirror::X => "miroir X",
            Mirror::Z => "miroir Z",
        };
        theme::chip(ui, icons::ARROWS_CLOCKWISE, &format!("rotation {rotation}"), false);
        theme::chip(ui, icons::FLIP_HORIZONTAL, mirror, false);
        theme::chip(ui, icons::MAP_PIN, &format!("décalage {} {} {}", t.offset.x, t.offset.y, t.offset.z), false);
    });
    if !rivals.is_empty() {
        ui.add_space(6.0);
        ui.label(
            RichText::new("Une autre position est presque aussi bonne (construction symétrique ?) : choisis la bonne.")
                .color(color::WARNING)
                .size(12.5),
        );
        for c in std::iter::once(best).chain(rivals.iter().copied()) {
            let text = format!("{}  ·  {:.0} %", c.transform.describe(), share(c) * 100.0);
            if ui.radio(*t == c.transform, text).clicked() {
                *t = c.transform;
            }
        }
    }
    ui.add_space(4.0);
    egui::CollapsingHeader::new(RichText::new("Ajuster").color(color::TEXT_DIM)).id_salt("align-adjust").show(
        ui,
        |ui| {
            egui::Grid::new("align-grid").num_columns(2).spacing(egui::vec2(12.0, 6.0)).show(ui, |ui| {
                ui.label("Rotation");
                theme::segmented(
                    ui,
                    &mut t.rotation,
                    &[(Rotation::R0, "0°"), (Rotation::R90, "90°"), (Rotation::R180, "180°"), (Rotation::R270, "270°")],
                );
                ui.end_row();
                ui.label("Miroir");
                theme::segmented(ui, &mut t.mirror, &[(Mirror::None, "aucun"), (Mirror::X, "X"), (Mirror::Z, "Z")]);
                ui.end_row();
                for (axis, label) in [(0, "Décalage X"), (1, "Décalage Y"), (2, "Décalage Z")] {
                    ui.label(label);
                    ui.horizontal(|ui| {
                        if ui.small_button("−").clicked() {
                            t.offset[axis] -= 1;
                        }
                        ui.add(egui::DragValue::new(&mut t.offset[axis]).speed(0.2));
                        if ui.small_button("+").clicked() {
                            t.offset[axis] += 1;
                        }
                    });
                    ui.end_row();
                }
            });
            if *t != best.transform
                && ui
                    .small_button(format!("{}  Revenir à la position trouvée", icons::ARROW_COUNTER_CLOCKWISE))
                    .clicked()
            {
                *t = best.transform;
            }
        },
    );
}
