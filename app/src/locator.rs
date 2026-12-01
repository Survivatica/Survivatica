//! "Where are these blocks?": the blocks are grouped into zones, the camera
//! visits them one by one with the rest of the build around, and the blocks
//! can be shown as they are or as they will be after the replacement.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{self, Align2, RichText};
use glam::IVec3;
use litestudio_schematic::{BlockBox, Structure};

use crate::icons;
use crate::jobs::Job;
use crate::pages::{Action, Page};
use crate::theme::{self, color, format_count};
use crate::viewport::Viewport3d;

/// Label of the "after" preview shown by the locator.
pub const AFTER_LABEL: &str = "Après remplacement";

/// Blocks closer than this (in cells of this size) belong to the same zone.
const CELL: i32 = 8;
/// A zone wider than this is cut into pieces, so each one fits the view.
const MAX_ZONE: i32 = 48;
/// Length of the highlight flash, in seconds.
const PULSE: f32 = 1.0;

/// Blocks grouped close together.
#[derive(Debug, Clone)]
pub struct Zone {
    pub bounds: BlockBox,
    /// The blocks, merged into runs along X (fewer outlines to draw).
    pub runs: Arc<[BlockBox]>,
    pub count: usize,
}

/// What to look for.
pub struct LocateRequest {
    pub label: String,
    /// Block ids (all their states).
    pub ids: Vec<String>,
    /// Source id → new id, to show the blocks after the replacement.
    pub mapping: Option<Arc<HashMap<String, String>>>,
}

fn bounds_of(points: &[IVec3]) -> BlockBox {
    let mut min = IVec3::MAX;
    let mut max = IVec3::MIN;
    for &p in points {
        min = min.min(p);
        max = max.max(p + IVec3::ONE);
    }
    BlockBox::new(min, max)
}

/// Consecutive blocks along X merged into boxes.
fn runs(points: &mut [IVec3]) -> Vec<BlockBox> {
    points.sort_by_key(|p| (p.y, p.z, p.x));
    let mut out: Vec<BlockBox> = Vec::new();
    for &p in points.iter() {
        if let Some(last) = out.last_mut()
            && last.max.x == p.x
            && last.min.y == p.y
            && last.min.z == p.z
        {
            last.max.x += 1;
        } else {
            out.push(BlockBox::new(p, p + IVec3::ONE));
        }
    }
    out
}

/// Group the blocks of `structure` whose id is in `ids` into zones, the
/// biggest first.
pub fn find_zones(structure: &Structure, ids: &HashSet<String>) -> Vec<Zone> {
    let wanted: Vec<bool> = structure.palette.iter().map(|b| ids.contains(b.id())).collect();
    let mut cells: HashMap<IVec3, Vec<IVec3>> = HashMap::new();
    for (&p, &s) in structure.positions.iter().zip(&structure.states) {
        if wanted[s as usize] {
            cells.entry(p.div_euclid(IVec3::splat(CELL))).or_default().push(p);
        }
    }
    // Connected groups of occupied cells (26-neighbourhood).
    let mut seen: HashSet<IVec3> = HashSet::new();
    let mut keys: Vec<IVec3> = cells.keys().copied().collect();
    keys.sort_by_key(|c| (c.y, c.z, c.x));
    let mut zones = Vec::new();
    for start in keys {
        if !seen.insert(start) {
            continue;
        }
        let mut component = vec![start];
        let mut queue = VecDeque::from([start]);
        while let Some(c) = queue.pop_front() {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let n = c + IVec3::new(dx, dy, dz);
                        if cells.contains_key(&n) && seen.insert(n) {
                            component.push(n);
                            queue.push_back(n);
                        }
                    }
                }
            }
        }
        // Too big to frame nicely: cut along a coarser grid.
        let mut pieces: HashMap<IVec3, Vec<IVec3>> = HashMap::new();
        let points: Vec<IVec3> = component.iter().flat_map(|c| cells[c].iter().copied()).collect();
        let b = bounds_of(&points);
        let size = b.size();
        if size.x.max(size.y).max(size.z) > MAX_ZONE {
            for p in points {
                pieces.entry(p.div_euclid(IVec3::splat(MAX_ZONE))).or_default().push(p);
            }
        } else {
            pieces.insert(IVec3::ZERO, points);
        }
        for (_, mut points) in pieces {
            let bounds = bounds_of(&points);
            let count = points.len();
            zones.push(Zone { bounds, runs: runs(&mut points).into(), count });
        }
    }
    zones.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.bounds.min.to_array().cmp(&b.bounds.min.to_array())));
    zones
}

pub struct Locator {
    pub label: String,
    mapping: Option<Arc<HashMap<String, String>>>,
    /// Document revision the zones were computed for.
    revision: u64,
    job: Option<Job<Vec<Zone>>>,
    zones: Vec<Zone>,
    current: usize,
    /// Keep the blocks outlined (otherwise only a short flash on arrival).
    pub highlight: bool,
    pulse: Option<Instant>,
    /// Showing the blocks after the replacement.
    after: bool,
}

impl Locator {
    pub fn new(ctx: &egui::Context, request: LocateRequest, structure: Arc<Structure>, revision: u64) -> Self {
        let ids: HashSet<String> = request.ids.into_iter().collect();
        let job = Job::spawn("Recherche des blocs", ctx, move |_| Ok(find_zones(&structure, &ids)));
        Self {
            label: request.label,
            mapping: request.mapping,
            revision,
            job: Some(job),
            zones: Vec::new(),
            current: 0,
            highlight: false,
            pulse: None,
            after: false,
        }
    }

    /// Still looking for the blocks.
    #[cfg(test)]
    pub fn searching(&self) -> bool {
        self.job.is_some()
    }

    /// The document changed: zones no longer match.
    pub fn is_stale(&self, revision: u64) -> bool {
        self.revision != revision
    }

    fn go(&mut self, viewport: &mut Viewport3d, index: usize) {
        if let Some(z) = self.zones.get(index) {
            self.current = index;
            viewport.look_at(z.bounds);
            self.pulse = Some(Instant::now());
        }
    }

    /// Poll the search, animate the highlight.
    pub fn update(&mut self, ctx: &egui::Context, viewport: &mut Viewport3d) {
        if let Some(r) = self.job.as_mut().and_then(Job::poll) {
            self.job = None;
            self.zones = r.unwrap_or_default();
            self.go(viewport, 0);
        }
        let Some(zone) = self.zones.get(self.current) else {
            viewport.set_highlight(None);
            return;
        };
        let t = self.pulse.map_or(f32::INFINITY, |p| p.elapsed().as_secs_f32() / PULSE);
        let alpha = if t < 1.0 {
            ctx.request_repaint();
            // Two flashes.
            (t * std::f32::consts::TAU).sin().abs().max(if self.highlight { 0.9 } else { 0.0 })
        } else if self.highlight {
            0.9
        } else {
            0.0
        };
        if alpha <= 0.01 {
            viewport.set_highlight(None);
        } else {
            viewport.set_highlight(Some((zone.runs.clone(), [1.0, 0.72, 0.05, alpha])));
        }
    }

    /// Floating bar over the 3D view. Returns false when closed.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        rect: egui::Rect,
        viewport: &mut Viewport3d,
        structure: &Structure,
        actions: &mut Vec<Action>,
    ) -> bool {
        let mut open = true;
        egui::Area::new(egui::Id::unique("locator"))
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(egui::pos2(rect.center().x, rect.min.y + 62.0))
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(color::CARD.gamma_multiply(0.97))
                    .stroke(egui::Stroke::new(1.0, color::WARNING.gamma_multiply(0.5)))
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(theme::icon(icons::MAP_PIN, 18.0).color(color::WARNING));
                            ui.label(RichText::new(&self.label).strong());
                            ui.separator();
                            if self.job.is_some() {
                                ui.spinner();
                                ui.label(RichText::new("Recherche des blocs…").color(color::TEXT_DIM));
                            } else if self.zones.is_empty() {
                                ui.label(RichText::new("Aucun de ces blocs dans le build").color(color::TEXT_DIM));
                            } else {
                                let n = self.zones.len();
                                if ui
                                    .add_enabled(n > 1, egui::Button::new(theme::icon(icons::CARET_LEFT, 16.0)))
                                    .on_hover_text("Zone précédente")
                                    .clicked()
                                {
                                    self.go(viewport, (self.current + n - 1) % n);
                                }
                                ui.label(RichText::new(format!("Zone {} / {n}", self.current + 1)).strong())
                                    .on_hover_text(
                                        "Zones du build qui contiennent ces blocs, les plus fournies d'abord",
                                    );
                                if ui
                                    .add_enabled(n > 1, egui::Button::new(theme::icon(icons::CARET_RIGHT, 16.0)))
                                    .on_hover_text("Zone suivante")
                                    .clicked()
                                {
                                    self.go(viewport, (self.current + 1) % n);
                                }
                                let z = &self.zones[self.current];
                                ui.label(
                                    RichText::new(format!("{} blocs", format_count(z.count as u64)))
                                        .color(color::TEXT_DIM),
                                );
                                if ui
                                    .button(theme::icon(icons::CROSSHAIR, 15.0))
                                    .on_hover_text("Recentrer sur la zone (et refaire clignoter les blocs)")
                                    .clicked()
                                {
                                    self.go(viewport, self.current);
                                }
                            }
                            ui.separator();
                            if let Some(mapping) = &self.mapping {
                                let mut after = self.after;
                                ui.selectable_value(&mut after, false, "Actuel")
                                    .on_hover_text("Les blocs tels qu'ils sont aujourd'hui");
                                ui.selectable_value(&mut after, true, "Après")
                                    .on_hover_text("Les blocs après le remplacement (aperçu, rien n'est modifié)");
                                if after != self.after {
                                    self.after = after;
                                    if after {
                                        let (s, _) = crate::pages::apply_mapping(structure, mapping);
                                        actions.push(Action::Preview(Some((AFTER_LABEL.to_owned(), Arc::new(s)))));
                                    } else {
                                        actions.push(Action::Preview(None));
                                    }
                                    self.pulse = Some(Instant::now());
                                }
                                ui.separator();
                            }
                            ui.checkbox(&mut self.highlight, "Surbrillance")
                                .on_hover_text("Garder les blocs encadrés (sinon ils clignotent 1 s à chaque zone)");
                            ui.separator();
                            if self.mapping.is_some()
                                && ui
                                    .button(format!("{}  Remplacement", icons::SWAP))
                                    .on_hover_text("Revenir à la page de remplacement")
                                    .clicked()
                            {
                                actions.push(Action::Navigate(Page::Replace));
                                open = false;
                            }
                            if ui.button(theme::icon(icons::X, 14.0)).on_hover_text("Fermer").clicked() {
                                open = false;
                            }
                        });
                    });
            });
        if !open {
            viewport.set_highlight(None);
            if self.after {
                actions.push(Action::Preview(None));
            }
        }
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litestudio_schematic::BlockState;

    fn structure(points: &[(IVec3, u32)]) -> Structure {
        Structure {
            palette: vec![BlockState::air(), BlockState::simple("stone"), BlockState::simple("dirt")],
            positions: points.iter().map(|p| p.0).collect(),
            states: points.iter().map(|p| p.1).collect(),
            source_boxes: vec![],
            tile_entities: vec![],
            entities: vec![],
            block_ticks: vec![],
            fluid_ticks: vec![],
            version: 7,
            sub_version: None,
            data_version: 0,
            metadata: Default::default(),
        }
    }

    #[test]
    fn far_apart_blocks_make_separate_zones() {
        let mut pts = vec![];
        for x in 0..5 {
            pts.push((IVec3::new(x, 0, 0), 1));
        }
        pts.push((IVec3::new(200, 10, 0), 1));
        pts.push((IVec3::new(3, 1, 0), 2));
        let s = structure(&pts);
        let zones = find_zones(&s, &HashSet::from(["minecraft:stone".to_owned()]));
        assert_eq!(zones.len(), 2);
        assert_eq!(zones[0].count, 5);
        assert_eq!(zones[0].runs.len(), 1, "a row of 5 blocks is one outline");
        assert_eq!(zones[0].bounds, BlockBox::new(IVec3::ZERO, IVec3::new(5, 1, 1)));
        assert_eq!(zones[1].count, 1);
    }

    #[test]
    fn long_walls_are_cut_into_viewable_zones() {
        let pts: Vec<_> = (0..200).map(|x| (IVec3::new(x, 0, 0), 1)).collect();
        let zones = find_zones(&structure(&pts), &HashSet::from(["minecraft:stone".to_owned()]));
        assert!(zones.len() >= 4);
        assert!(zones.iter().all(|z| z.bounds.size().x <= MAX_ZONE));
        assert_eq!(zones.iter().map(|z| z.count).sum::<usize>(), 200);
    }
}
