//! Clean up: take blocks out of the schematic, four ways, or double it.
//! * **Smart**: the blocks nobody will ever see (terrain saved under
//!   the build, dark caves, the core of solid walls), see `litestudio_prune`.
//! * **By height**: everything below and/or above a height, typed or
//!   picked on a block in the 3D view.
//! * **By type**: every block of the chosen types (all the water...).
//! * **Interiors**: the inside of the buildings (furniture, inner walls,
//!   floors between storeys), keeping their shell and the big halls that
//!   open wide, see `litestudio_interiors`. Unsure zones are kept until
//!   included from a list or by clicking them in the 3D view.
//! * **Upscale ×2**: the build twice as big with walls and floors still one
//!   block thick and no holes, see `litestudio_upscale`.
//!
//! Every tab is recomputed live in the background and shares the same 3D
//! preview (schematic / after / what goes) and the same action button,
//! pinned at the bottom of the panel: one undoable edit.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{self, Align, Layout, RichText};
use litestudio_interiors::{Analysis as InteriorAnalysis, Config as InteriorConfig, Doubt};
use litestudio_prune::{Analysis, Config, Ground, analyse};
use litestudio_schematic::Structure;
use litestudio_upscale::{Options as UpscaleOptions, Report as UpscaleReport, smart_x2_structure};

use super::{Action, PageContext, short_id as short};
use crate::icons;
use crate::jobs::Job;
use crate::notifications::Level;
use crate::resources::IconKey;
use crate::theme::{self, color, format_count};
use crate::viewport::OverlayBox;

const RESULT_LABEL: &str = "after clean-up";
const REMOVED_LABEL: &str = "blocks removed by the clean-up";
const UPSCALE_LABEL: &str = "smart ×2";
const UNSURE_LABEL: &str = "unsure interiors";
/// Kept unsure zones in the "Unsure" view (sRGB) and their boxes (linear).
const UNSURE_TINT: [u8; 3] = [255, 150, 30];
const UNSURE_BOX: [f32; 4] = [1.0, 0.45, 0.05, 1.0];
const INCLUDED_BOX: [f32; 4] = [0.9, 0.12, 0.08, 1.0];
const HALL_BOX: [f32; 4] = [0.15, 0.45, 1.0, 1.0];
/// Unsure zones listed in the panel (the others are reached by clicking).
const LISTED_ZONES: usize = 40;
/// Block types listed under the result.
const TOP_TYPES: usize = 6;
/// Largest ×2 computed (cells of the doubled box): about 1.5 GB of work
/// memory. The Nether castle (181×80×181) is 21 million.
const UPSCALE_MAX_CELLS: u64 = 120_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Smart,
    Height,
    Types,
    Interiors,
    Upscale,
}

/// What the 3D view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Show {
    Schematic,
    Result,
    Removed,
    /// What the unsure interior zones would take.
    Unsure,
}

impl Show {
    fn label(self) -> Option<&'static str> {
        match self {
            Show::Schematic => None,
            Show::Result => Some(RESULT_LABEL),
            Show::Removed => Some(REMOVED_LABEL),
            Show::Unsure => Some(UNSURE_LABEL),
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
    Interiors {
        config: InteriorConfig,
        /// Zones (by anchor) included or kept against the default, sorted.
        choices: Vec<([i32; 3], bool)>,
    },
    Upscale {
        hollow: bool,
    },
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
    /// Upscale ×2 details (then `kept` is the doubled build).
    upscale: Option<UpscaleReport>,
    interiors: Option<InteriorsOutcome>,
    removed_count: usize,
    kept: Arc<Structure>,
    removed: Arc<Structure>,
    /// (palette index, removed count), most removed first.
    per_state: Vec<(u32, u64)>,
    total: usize,
}

/// Details of an interior removal.
struct InteriorsOutcome {
    analysis: Arc<InteriorAnalysis>,
    /// Zones removed (same indices as `analysis.zones`).
    included: Vec<bool>,
    /// What the unsure zones take: included ones in their colours, kept ones
    /// with palette entries from `tint_from` on (drawn tinted).
    unsure: Arc<Structure>,
    tint_from: u32,
    entities_removed: usize,
}

fn compute(
    structure: &Structure,
    request: &Request,
    cancel: &std::sync::atomic::AtomicBool,
    cache: Option<Arc<InteriorAnalysis>>,
) -> Result<Outcome, String> {
    if let Request::Upscale { hollow } = request {
        let (doubled, report) =
            smart_x2_structure(structure, &UpscaleOptions { hollow: *hollow }).map_err(|e| e.to_string())?;
        let mut removed = structure.clone();
        removed.retain_blocks(|_| false);
        return Ok(Outcome {
            analysis: None,
            upscale: Some(report),
            interiors: None,
            removed_count: 0,
            kept: Arc::new(doubled),
            removed: Arc::new(removed),
            per_state: Vec::new(),
            total: structure.block_count(),
        });
    }
    if let Request::Interiors { config, choices } = request {
        let analysis = match cache {
            Some(a) => a,
            None => Arc::new(litestudio_interiors::analyse(structure, config, cancel)?),
        };
        let included: Vec<bool> = analysis
            .zones
            .iter()
            .map(|z| {
                let a = z.anchor.to_array();
                choices.iter().find(|(c, _)| *c == a).map_or(z.is_sure(), |&(_, on)| on)
            })
            .collect();
        let unsure = |i: usize| !analysis.zones[i].is_sure();
        let r = analysis.removal(structure, |i| included[i]);
        let taken = analysis.removal(structure, |i| unsure(i) && included[i]);
        let kept = analysis.removal(structure, |i| unsure(i) && !included[i]);
        let tint_from = structure.palette.len() as u32;
        let mut view = structure.clone();
        view.palette.extend(structure.palette.iter().cloned());
        for (st, &k) in view.states.iter_mut().zip(&kept.remove) {
            if k {
                *st += tint_from;
            }
        }
        view.retain_blocks(|i| taken.remove[i] || kept.remove[i]);
        view.entities.clear();
        let mut outcome = removal_outcome(structure, &r.remove, None);
        outcome.kept = Arc::new(r.kept(structure));
        outcome.removed = Arc::new(r.removed_only(structure));
        outcome.interiors = Some(InteriorsOutcome {
            analysis,
            included,
            unsure: Arc::new(view),
            tint_from,
            entities_removed: r.entities_removed,
        });
        return Ok(outcome);
    }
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
        Request::Upscale { .. } | Request::Interiors { .. } => unreachable!("handled above"),
    };
    Ok(removal_outcome(structure, &remove, analysis))
}

/// The schematic split by `remove` (one flag per block).
fn removal_outcome(structure: &Structure, remove: &[bool], analysis: Option<Analysis>) -> Outcome {
    let mut kept = structure.clone();
    let removed_count = kept.retain_blocks(|i| !remove[i]);
    let mut removed = structure.clone();
    removed.retain_blocks(|i| remove[i]);
    let mut counts = vec![0u64; structure.palette.len()];
    for (&st, _) in structure.states.iter().zip(remove).filter(|(_, r)| **r) {
        counts[st as usize] += 1;
    }
    let mut per_state: Vec<(u32, u64)> =
        counts.into_iter().enumerate().filter(|&(_, n)| n > 0).map(|(i, n)| (i as u32, n)).collect();
    per_state.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    Outcome {
        analysis,
        upscale: None,
        interiors: None,
        removed_count,
        kept: Arc::new(kept),
        removed: Arc::new(removed),
        per_state,
        total: structure.block_count(),
    }
}

/// Does a block name belong to a group.
type Belongs = fn(&str) -> bool;

/// Quick groups of the "By type" tab: (label, does this block name belong).
const GROUPS: &[(&str, Belongs)] = &[
    ("Liquids", |n| matches!(n, "water" | "lava" | "bubble_column")),
    ("Vegetation", |n| {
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
    // Smart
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
    // By height
    below_on: bool,
    below: i32,
    above_on: bool,
    above: i32,
    picking: Option<Bound>,
    // By type
    types: Vec<String>,
    type_filter: String,
    // Interiors
    interior: InteriorConfig,
    /// Zones (by anchor) included or kept against their default.
    zone_choices: HashMap<[i32; 3], bool>,
    /// Clicks in the 3D view include or keep a zone.
    picking_zone: bool,
    show_halls: bool,
    /// Last interior analysis (revision, settings): reused when only the choices change.
    interior_cache: Option<(u64, InteriorConfig, Arc<InteriorAnalysis>)>,
    // Upscale ×2
    hollow: bool,
    /// No ×2 of the ×2 just applied until asked: it would start on its own.
    upscale_paused: bool,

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
            interior: InteriorConfig::default(),
            zone_choices: HashMap::new(),
            picking_zone: false,
            show_halls: false,
            interior_cache: None,
            hollow: false,
            upscale_paused: false,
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

    #[cfg(test)]
    pub fn interiors_tab_for_test(&mut self, large_room: u32) {
        self.tab = Tab::Interiors;
        self.interior.large_room = large_room;
    }

    /// Include every unsure zone of the last analysis.
    #[cfg(test)]
    pub fn include_unsure_for_test(&mut self) {
        if let Some((_, _, a)) = &self.interior_cache {
            for z in a.zones.iter().filter(|z| !z.is_sure()) {
                self.zone_choices.insert(z.anchor.to_array(), true);
            }
        }
    }

    #[cfg(test)]
    pub fn show_unsure_for_test(&mut self) {
        self.show = Show::Unsure;
    }

    #[cfg(test)]
    pub fn upscale_tab_for_test(&mut self, hollow: bool) {
        self.tab = Tab::Upscale;
        self.hollow = hollow;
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
            Tab::Interiors => {
                let mut choices: Vec<([i32; 3], bool)> = self.zone_choices.iter().map(|(&a, &on)| (a, on)).collect();
                choices.sort();
                Request::Interiors { config: self.interior, choices }
            }
            Tab::Upscale => Request::Upscale { hollow: self.hollow },
        }
    }

    /// The interior analysis of the open schematic with the current settings.
    fn interior_analysis(&self, revision: u64) -> Option<&Arc<InteriorAnalysis>> {
        self.interior_cache.as_ref().filter(|(r, c, _)| *r == revision && *c == self.interior).map(|(_, _, a)| a)
    }

    /// Is a zone removed with the current choices.
    fn zone_included(&self, z: &litestudio_interiors::Zone) -> bool {
        self.zone_choices.get(&z.anchor.to_array()).copied().unwrap_or(z.is_sure())
    }

    fn set_zone(&mut self, z: &litestudio_interiors::Zone, on: bool) {
        if on == z.is_sure() {
            self.zone_choices.remove(&z.anchor.to_array());
        } else {
            self.zone_choices.insert(z.anchor.to_array(), on);
        }
    }

    /// Boxes drawn over the 3D view: unsure zones (orange, red once
    /// included), sure zones kept by hand (orange), big halls kept (blue).
    pub fn overlays(&self, cx: &PageContext) -> Vec<OverlayBox> {
        let Some(doc) = cx.doc else { return Vec::new() };
        if self.tab != Tab::Interiors {
            return Vec::new();
        }
        let Some(a) = self.interior_analysis(doc.revision) else { return Vec::new() };
        let mut out: Vec<OverlayBox> = a
            .zones
            .iter()
            .filter_map(|z| {
                let on = self.zone_included(z);
                match (z.is_sure(), on) {
                    (false, true) => Some(INCLUDED_BOX),
                    (false, false) | (true, false) => Some(UNSURE_BOX),
                    (true, true) => None,
                }
                .map(|color| OverlayBox { bounds: z.bounds, color })
            })
            .collect();
        if self.show_halls {
            out.extend(a.halls.iter().map(|h| OverlayBox { bounds: h.bounds, color: HALL_BOX }));
        }
        out
    }

    /// Why the ×2 is not computed for this schematic, if so.
    fn upscale_blocked(&self, structure: &Structure) -> Option<String> {
        let b = structure.content_bounds()?;
        let n = b.size();
        let cells = [n.x, n.y, n.z].iter().map(|&v| (2 * v as u64).saturating_sub(1)).product::<u64>();
        (cells > UPSCALE_MAX_CELLS).then(|| {
            format!(
                "The doubled build would be {}×{}×{}: too big to compute here. Split it first.",
                2 * n.x - 1,
                2 * n.y - 1,
                2 * n.z - 1
            )
        })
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
        if let Some(picked) = cx.viewport.take_picked() {
            if self.picking_zone {
                // Toggle the zone clicked, and keep picking.
                let zone =
                    self.interior_analysis(doc.revision).and_then(|a| Some(a.zones[a.zone_at(picked.pos)?].clone()));
                match zone {
                    Some(z) => {
                        let on = !self.zone_included(&z);
                        self.set_zone(&z, on);
                    }
                    None => cx.notify(Level::Info, "No interior zone there."),
                }
                cx.viewport.picking = true;
            } else if let Some(bound) = self.picking.take() {
                match bound {
                    Bound::Below => (self.below_on, self.below) = (true, picked.pos.y),
                    Bound::Above => (self.above_on, self.above) = (true, picked.pos.y),
                }
            }
        }
        if !cx.viewport.picking {
            self.picking = None;
            self.picking_zone = false;
        }
        if let Some(r) = self.job.as_mut().and_then(|(_, j)| j.poll()) {
            let (key, _) = self.job.take().expect("polled above");
            match r {
                Ok(o) => {
                    if let (Request::Interiors { config, .. }, Some(i)) = (&key.request, &o.interiors) {
                        self.interior_cache = Some((key.revision, *config, i.analysis.clone()));
                    }
                    self.result = Some((key, Arc::new(o)));
                }
                Err(e) => cx.notify(Level::Error, e),
            }
        }
        let key = Key { revision: doc.revision, request: self.request() };
        let up_to_date = self.result.as_ref().is_some_and(|(k, _)| *k == key);
        let upscale_held = matches!(key.request, Request::Upscale { .. })
            && (self.upscale_paused || self.upscale_blocked(doc.structure()).is_some());
        if !up_to_date && self.job.is_none() && !upscale_held {
            let structure = doc.structure().clone();
            let request = key.request.clone();
            let cache = self.interior_analysis(doc.revision).cloned();
            let job = Job::spawn("Clean-up analysis", &cx.ctx, move |job| {
                compute(&structure, &request, job.cancel_flag(), cache)
            });
            self.job = Some((key, job));
        }
    }

    /// Keep the 3D view in sync with `show` and the latest result.
    fn sync_preview(&mut self, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        let ours = doc
            .preview
            .as_ref()
            .is_some_and(|p| [RESULT_LABEL, REMOVED_LABEL, UPSCALE_LABEL, UNSURE_LABEL].contains(&p.label.as_str()));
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
        // A clean-up result is not a ×2 and the other way round.
        let upscale = matches!(key.request, Request::Upscale { .. });
        if upscale != (self.tab == Tab::Upscale) {
            return;
        }
        // The unsure view belongs to the interiors.
        if self.show == Show::Unsure && outcome.interiors.is_none() {
            return;
        }
        match self.show.label() {
            Some(label) if self.show == Show::Unsure => {
                let i = outcome.interiors.as_ref().expect("checked above");
                cx.push(Action::PreviewTinted {
                    label: label.to_owned(),
                    structure: i.unsure.clone(),
                    tint_from: i.tint_from,
                    color: UNSURE_TINT,
                });
            }
            Some(label) => {
                let label = if upscale { UPSCALE_LABEL } else { label };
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
        if self.tab != Tab::Interiors && self.picking_zone {
            self.picking_zone = false;
            cx.viewport.picking = false;
        }
        self.poll(cx);
        let Some(doc) = cx.doc else { return };
        let current = self.result.clone().filter(|(k, _)| k.revision == doc.revision && k.request == self.request());

        let upscale = self.tab == Tab::Upscale;
        if upscale && self.show == Show::Removed {
            self.show = Show::Result;
        }
        if self.tab != Tab::Interiors && self.show == Show::Unsure {
            self.show = if upscale { Show::Result } else { Show::Removed };
        }

        // Pinned at the bottom: preview and the action.
        theme::footer(ui, "prune", |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::icon(icons::EYE, 15.0).color(color::TEXT_DIM));
                if upscale {
                    theme::segmented(ui, &mut self.show, &[(Show::Schematic, "Schematic"), (Show::Result, "×2")]);
                } else if self.tab == Tab::Interiors {
                    theme::segmented(
                        ui,
                        &mut self.show,
                        &[
                            (Show::Schematic, "Schematic"),
                            (Show::Result, "After"),
                            (Show::Removed, "Removed"),
                            (Show::Unsure, "Unsure"),
                        ],
                    );
                } else {
                    theme::segmented(
                        ui,
                        &mut self.show,
                        &[(Show::Schematic, "Schematic"), (Show::Result, "After"), (Show::Removed, "Removed")],
                    );
                }
            });
            ui.add_space(6.0);
            if upscale {
                let report = current.as_ref().and_then(|(_, o)| o.upscale.as_ref().map(|r| (r, o.kept.clone())));
                let r = ui.add_enabled_ui(report.is_some() && !cx.busy, |ui| {
                    let text = match &report {
                        Some((r, _)) => {
                            format!("{}  Apply ×2 ({} blocks)", icons::MAGIC_WAND, format_count(r.output_blocks as u64))
                        }
                        None => format!("{}  Apply ×2", icons::MAGIC_WAND),
                    };
                    theme::primary_button(ui, text)
                        .on_hover_text("Changes the schematic (undo with Ctrl+Z). Remember to export it afterwards.")
                });
                if r.inner.clicked()
                    && let Some((report, doubled)) = report
                {
                    let label = format!(
                        "Smart ×2: {} blocks become {}",
                        format_count(report.source_blocks as u64),
                        format_count(report.output_blocks as u64)
                    );
                    cx.push(Action::Edit { label, kind: "upscale", structure: doubled });
                    self.show = Show::Schematic;
                    self.shown = None;
                    self.upscale_paused = true;
                }
                return;
            }
            let n = current.as_ref().map_or(0, |(_, o)| o.removed_count);
            let enabled = n > 0 && !cx.busy && !self.heights_conflict();
            let r = ui.add_enabled_ui(enabled, |ui| {
                theme::primary_button(ui, format!("{}  Remove {} blocks", icons::TRASH, format_count(n as u64)))
                    .on_hover_text("Changes the schematic (undo with Ctrl+Z). Remember to export it afterwards.")
            });
            if r.inner.clicked()
                && let Some((key, o)) = &current
            {
                let n = format_count(o.removed_count as u64);
                let label = match &key.request {
                    Request::Smart(_) => format!("Clean up: {n} buried blocks removed"),
                    Request::Height(below, above) => {
                        let mut parts = Vec::new();
                        if let Some(y) = below {
                            parts.push(format!("below Y {y}"));
                        }
                        if let Some(y) = above {
                            parts.push(format!("above Y {y}"));
                        }
                        format!("Cut {} ({n} blocks)", parts.join(" and "))
                    }
                    Request::Types(ids) => {
                        let names: Vec<&str> = ids.iter().map(|id| short(id)).collect();
                        let what = if names.len() <= 3 { names.join(", ") } else { format!("{} types", names.len()) };
                        format!("Deleted: {what} ({n} blocks)")
                    }
                    Request::Interiors { .. } => {
                        let zones = o.interiors.as_ref().map_or(0, |i| i.included.iter().filter(|&&on| on).count());
                        format!("Interiors emptied: {n} blocks ({zones} zones)")
                    }
                    Request::Upscale { .. } => unreachable!("upscale has its own button"),
                };
                let kind = if matches!(key.request, Request::Interiors { .. }) { "interiors" } else { "prune" };
                cx.push(Action::Edit { label, kind, structure: o.kept.clone() });
                self.show = Show::Schematic;
                self.shown = None;
                self.zone_choices.clear();
            }
        });

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            theme::segmented(
                ui,
                &mut self.tab,
                &[
                    (Tab::Smart, "Smart"),
                    (Tab::Height, "By height"),
                    (Tab::Types, "By type"),
                    (Tab::Interiors, "Interiors"),
                    (Tab::Upscale, "Upscale ×2"),
                ],
            );
            ui.add_space(6.0);
            match self.tab {
                Tab::Smart => self.smart_ui(ui, cx),
                Tab::Height => self.height_ui(ui, cx),
                Tab::Types => self.types_ui(ui, cx),
                Tab::Interiors => self.interiors_ui(ui, cx),
                Tab::Upscale => self.upscale_ui(ui, cx),
            }
            ui.add_space(10.0);
            theme::section_title(ui, icons::CHART_LINE_UP, "Result");
            let outcome = current.as_ref().map(|(_, o)| o.as_ref());
            if self.tab == Tab::Upscale {
                let held = self.upscale_paused || self.upscale_blocked(doc.structure()).is_some();
                upscale_card(ui, outcome, self.job.is_some(), held);
            } else {
                result_card(ui, cx, outcome, self.job.is_some());
            }
        });
        self.sync_preview(cx);
    }

    fn smart_ui(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        ui.label(
            RichText::new(
                "Removes the blocks nobody will ever see: terrain under the build, caves left in the dark, the \
                 core of solid walls. Everything touching visible air (sky, paths, tunnels, rooms, water) is \
                 kept to the chosen thickness, whatever the block type.",
            )
            .color(color::TEXT_DIM)
            .size(12.5),
        );
        ui.add_space(6.0);
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Kept thickness");
                ui.add(egui::Slider::new(&mut self.skin, 1..=6).suffix(" block(s)"));
            })
            .response
            .on_hover_text(
                "Number of layers kept against visible air. 1: only the surface; \
                 2 or more: a margin so no hole shows when you dig next to it.",
            );
            ui.add_space(4.0);
            ui.checkbox(&mut self.dark, "Ignore dark caves").on_hover_text(
                "Air only counts if it is lit as in the game: by the sky (light drops one level per block \
                 away from an opening) or by a placed source (torch, lantern, glowstone…). Natural caves, dark \
                 past their entrance, go; a lit tunnel or room stays, even if sealed. Lava, magma and glow \
                 lichen don't count.",
            );
            if self.dark {
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.add(egui::Slider::new(&mut self.min_light, 1..=12).text("minimum light"))
                        .on_hover_text("1: the faintest light is enough. Higher: only well-lit areas count.");
                });
            }
            ui.add_space(4.0);
            ui.label("Ground around the build").on_hover_text(
                "When the build was cut out of its terrain (an island, empty all around down to the bottom), \
                 the air around it below this level counts as terrain: its sides and underside are no longer \
                 \"visible\". Auto: the height where the build meets the void.",
            );
            let auto = self.auto_ground();
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                let auto_label = auto.map_or_else(|| "Auto".to_owned(), |y| format!("Auto (Y {y})"));
                if ui.selectable_label(self.ground == GroundMode::Auto, auto_label).clicked() {
                    self.ground = GroundMode::Auto;
                }
                if ui.selectable_label(self.ground == GroundMode::Manual, "Choose").clicked() {
                    if self.ground != GroundMode::Manual
                        && let Some(y) = auto
                    {
                        self.ground_y = y;
                    }
                    self.ground = GroundMode::Manual;
                }
                if ui
                    .selectable_label(self.ground == GroundMode::Off, "None")
                    .on_hover_text("Floating build: its sides and underside are visible.")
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
                            .text("Ground Y")
                            .clamping(egui::SliderClamping::Always),
                    );
                });
            }
            egui::CollapsingHeader::new(RichText::new("Safeguards").color(color::TEXT_DIM))
                .id_salt("prune-protections")
                .show(ui, |ui| {
                    ui.checkbox(&mut self.keep_block_entities, "Keep blocks with contents")
                        .on_hover_text("Chests, barrels, signs, spawners… even when buried.");
                    ui.checkbox(&mut self.pockets, "Keep sealed cavities").on_hover_text(
                        "An air pocket with no access to the sky and no light counts as visible air from this size \
                         up.",
                    );
                    if self.pockets {
                        ui.horizontal(|ui| {
                            ui.add_space(24.0);
                            ui.label(RichText::new("from").color(color::TEXT_DIM));
                            ui.add(egui::DragValue::new(&mut self.min_pocket).range(1..=1_000_000).speed(4.0));
                            ui.label(RichText::new("air blocks").color(color::TEXT_DIM));
                        });
                    }
                    let bounds = doc.structure().bounds();
                    if ui.checkbox(&mut self.limit_y, "Remove nothing above a height").changed()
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
                "Removes everything below one height and/or above another. Type the value, or click the target \
                 then a block in the 3D view to take its height.",
            )
            .color(color::TEXT_DIM)
            .size(12.5),
        );
        ui.add_space(6.0);
        let range = b.min.y..=b.max.y - 1;
        theme::card(ui, |ui| {
            for (bound, label, on, y) in [
                (Bound::Below, "Remove below Y", &mut self.below_on, &mut self.below),
                (Bound::Above, "Remove above Y", &mut self.above_on, &mut self.above),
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
                            .on_hover_text("Pick the height by clicking a block in the 3D view (Esc: cancel)");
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
                    ui.label(RichText::new("Click a block in the 3D view…").color(color::ACCENT).size(12.0));
                }
            }
            ui.add_space(2.0);
            if self.heights_conflict() {
                ui.label(
                    RichText::new(format!(
                        "{}  The lower limit (Y {}) is above the upper limit (Y {}): everything would be removed.",
                        icons::WARNING,
                        self.below,
                        self.above
                    ))
                    .color(color::WARNING)
                    .size(12.0),
                );
            }
            let kept = match (self.below_on, self.above_on) {
                (true, true) => format!("Keeps Y {} to Y {}", self.below, self.above),
                (true, false) => format!("Keeps from Y {} up", self.below),
                (false, true) => format!("Keeps up to Y {}", self.above),
                (false, false) => "Tick at least one limit.".to_owned(),
            };
            ui.label(
                RichText::new(format!("{kept}  ·  schematic from Y {} to Y {}", b.min.y, b.max.y - 1))
                    .color(color::TEXT_FAINT)
                    .size(12.0),
            );
        });
    }

    fn upscale_ui(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        ui.label(
            RichText::new(
                "Makes the build twice as big in every direction while keeping its shape: walls, floors and roofs \
                 stay one block thick, slabs and stairs keep their role, and no hole opens (seams, diagonals, \
                 glass with light behind it). The centre line of a symmetric build stays one block wide.",
            )
            .color(color::TEXT_DIM)
            .size(12.5),
        );
        ui.add_space(6.0);
        theme::card(ui, |ui| {
            ui.checkbox(&mut self.hollow, "Hollow out solid masses").on_hover_text(
                "Removes the full opaque blocks buried on every side (26 neighbours) in other full opaque blocks: \
                 nothing visible changes, fewer blocks to gather.",
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Kept once, against their support: torches, flowers, buttons, signs… Doors, beds and tall \
                     plants keep both halves; fences, walls and panes reach what they touch; containers keep \
                     their contents. Entities (item frames, armour stands) are not copied.",
                )
                .color(color::TEXT_FAINT)
                .size(12.0),
            );
        });
        if let Some(why) = self.upscale_blocked(doc.structure()) {
            ui.add_space(4.0);
            ui.label(RichText::new(format!("{}  {why}", icons::WARNING)).color(color::WARNING).size(12.0));
        } else if self.upscale_paused {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("×2 applied.").color(color::TEXT_DIM).size(12.5));
                if ui.small_button("Double again").clicked() {
                    self.upscale_paused = false;
                }
            });
        }
    }

    fn interiors_ui(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        ui.label(
            RichText::new(
                "Empties the buildings: furniture, inner walls, floors between storeys and stairs go, the shell \
                 stays (outer walls, roof, lowest floor), so nothing changes from outside. Big halls that open wide \
                 onto the outside (a throne room under arches) are kept.",
            )
            .color(color::TEXT_DIM)
            .size(12.5),
        );
        ui.add_space(6.0);
        let c = &mut self.interior;
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Open from");
                ui.add(egui::Slider::new(&mut c.opening, 2..=8).suffix(" blocks"));
            })
            .response
            .on_hover_text(
                "A space reached through an opening at least this wide and this tall counts as outside and is \
                 kept: halls under arches, covered markets. Doors, doorways and windows smaller than this close a \
                 room.",
            );
            ui.horizontal(|ui| {
                ui.label("Shell kept");
                ui.add(egui::Slider::new(&mut c.shell, 1..=3).suffix(" block(s)"));
            })
            .response
            .on_hover_text("Layers kept against the outside, diagonals included.");
            ui.add_space(4.0);
            ui.checkbox(&mut c.inner_walls, "Remove inner walls").on_hover_text("Walls between two rooms.");
            ui.checkbox(&mut c.floors, "Remove floors between storeys")
                .on_hover_text("Floors and ceilings with the inside above and below. The lowest floor always stays.");
            if c.inner_walls || c.floors {
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.add(egui::Slider::new(&mut c.inner_thickness, 1..=3).text("thick at most"));
                });
            }
            ui.checkbox(&mut c.keep_containers, "Keep containers")
                .on_hover_text("Chests, barrels, furnaces, shulker boxes… and what is in them.");
            ui.horizontal(|ui| {
                ui.label("Unsure from");
                ui.add(egui::DragValue::new(&mut c.large_room).range(100..=1_000_000).speed(20.0));
                ui.label(RichText::new("air blocks").color(color::TEXT_DIM));
            })
            .response
            .on_hover_text(
                "Bigger interiors are not removed unless you include them: a closed hall may be worth keeping. \
                 Interiors whose openings are wide for their size are unsure too.",
            );
        });

        ui.add_space(10.0);
        theme::section_title(ui, icons::WARNING_CIRCLE, "Zones to check");
        let Some(analysis) = self.interior_analysis(doc.revision).cloned() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Looking for interiors…").color(color::TEXT_DIM));
            });
            return;
        };
        ui.horizontal_wrapped(|ui| {
            let pick = ui
                .add(egui::Button::new(
                    RichText::new(format!("{}  Pick in 3D", icons::CURSOR_CLICK)).color(if self.picking_zone {
                        color::ACCENT
                    } else {
                        color::TEXT
                    }),
                ))
                .on_hover_text("Click zones in the 3D view to remove or keep them (Esc: stop).");
            if pick.clicked() {
                self.picking_zone = !self.picking_zone;
                cx.viewport.picking = self.picking_zone;
                if self.picking_zone && self.show == Show::Schematic {
                    self.show = Show::Unsure;
                }
            }
            ui.checkbox(&mut self.show_halls, "Halls kept").on_hover_text("Outline the big open halls kept, in blue.");
        });
        ui.label(
            RichText::new("Boxes in 3D: orange kept, red removed (unsure zones), blue open halls kept.")
                .color(color::TEXT_FAINT)
                .size(12.0),
        );
        if self.picking_zone {
            ui.label(RichText::new("Click a zone in the 3D view…").color(color::ACCENT).size(12.0));
        }
        let mut unsure: Vec<usize> = (0..analysis.zones.len()).filter(|&z| !analysis.zones[z].is_sure()).collect();
        unsure.sort_by_key(|&z| std::cmp::Reverse(analysis.zones[z].blocks));
        let kept_by_hand: Vec<usize> = (0..analysis.zones.len())
            .filter(|&z| analysis.zones[z].is_sure() && !self.zone_included(&analysis.zones[z]))
            .collect();
        ui.add_space(4.0);
        if unsure.is_empty() {
            ui.label(
                RichText::new("No unsure zone: every interior found is removed.").color(color::TEXT_DIM).size(12.5),
            );
        } else {
            ui.horizontal(|ui| {
                let n = unsure.iter().filter(|&&z| self.zone_included(&analysis.zones[z])).count();
                ui.label(RichText::new(format!("{n} of {} removed", unsure.len())).color(color::TEXT_DIM).size(12.5));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Keep all").clicked() {
                        for &z in &unsure {
                            self.set_zone(&analysis.zones[z], false);
                        }
                    }
                    if ui.small_button("Remove all").clicked() {
                        for &z in &unsure {
                            self.set_zone(&analysis.zones[z], true);
                        }
                    }
                });
            });
            for &z in unsure.iter().take(LISTED_ZONES) {
                let zone = &analysis.zones[z];
                let mut on = self.zone_included(zone);
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut on, "").on_hover_text("Remove this interior").changed() {
                        self.set_zone(zone, on);
                    }
                    let s = zone.bounds.size();
                    let why = match zone.doubt {
                        Some(Doubt::Large) => "Large",
                        Some(Doubt::Opening) => "Wide openings",
                        None => "",
                    };
                    ui.label(RichText::new(why).size(13.0)).on_hover_text(match zone.doubt {
                        Some(Doubt::Large) => "Big interior: maybe a closed hall worth keeping.",
                        _ => "Its openings onto the outside are wide for its size: a recess, a covered passage?",
                    });
                    ui.label(RichText::new(format!("{}×{}×{}", s.x, s.y, s.z)).color(color::TEXT_DIM).size(12.5));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new(theme::icon(icons::CROSSHAIR, 14.0)).frame(false))
                            .on_hover_text("Look at it in the 3D view")
                            .clicked()
                        {
                            cx.viewport.look_at(zone.bounds);
                        }
                        ui.label(
                            RichText::new(format!("≈ {}", format_count(u64::from(zone.blocks))))
                                .color(color::TEXT_DIM)
                                .size(12.5),
                        );
                    });
                });
            }
            if unsure.len() > LISTED_ZONES {
                ui.label(
                    RichText::new(format!("and {} smaller ones: pick them in 3D", unsure.len() - LISTED_ZONES))
                        .color(color::TEXT_FAINT)
                        .size(12.0),
                );
            }
        }
        if !kept_by_hand.is_empty() {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{} sure zone(s) kept by hand", kept_by_hand.len()))
                        .color(color::TEXT_DIM)
                        .size(12.5),
                );
                if ui.small_button("Remove them again").clicked() {
                    for &z in &kept_by_hand {
                        self.set_zone(&analysis.zones[z], true);
                    }
                }
            });
        }
    }

    fn types_ui(&mut self, ui: &mut egui::Ui, cx: &mut PageContext) {
        let Some(doc) = cx.doc else { return };
        let s = doc.structure();
        ui.label(
            RichText::new("Removes every block of the ticked types (all the water, all the vegetation…).")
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
            if !self.types.is_empty() && ui.small_button("Untick all").clicked() {
                self.types.clear();
            }
        });
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.type_filter)
                .id(crate::pages::search_id())
                .hint_text(format!("{}  Filter…", icons::MAGNIFYING_GLASS))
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

fn upscale_card(ui: &mut egui::Ui, outcome: Option<&Outcome>, running: bool, held: bool) {
    theme::card(ui, |ui| {
        let Some(r) = outcome.and_then(|o| o.upscale.as_ref()) else {
            ui.horizontal(|ui| {
                if held {
                    ui.label(RichText::new("—").color(color::TEXT_DIM));
                } else {
                    ui.spinner();
                    ui.label(RichText::new(if running { "Doubling…" } else { "…" }).color(color::TEXT_DIM));
                }
            });
            return;
        };
        let fraction = r.output_blocks as f32 / r.plain_x2_blocks.max(1) as f32;
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} blocks", format_count(r.output_blocks as u64))).size(20.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{:.0}% of a plain ×2", fraction * 100.0)).color(color::TEXT_DIM))
                    .on_hover_text("A plain ×2 turns every block into 2×2×2 blocks.");
            });
        });
        theme::meter(ui, fraction, color::ACCENT);
        ui.add_space(4.0);
        let size = |v: litestudio_schematic::IVec3| format!("{}×{}×{}", v.x, v.y, v.z);
        theme::kv(ui, "Size", format!("{} (was {})", size(r.output_size), size(r.source_size)));
        theme::kv(ui, "Blocks before", format_count(r.source_blocks as u64));
        theme::kv(
            ui,
            "Saved on a plain ×2",
            format!("≈ {} stacks", format_count(r.plain_x2_blocks.saturating_sub(r.output_blocks).div_ceil(64) as u64)),
        );
        if r.hollowed > 0 {
            theme::kv(ui, "Hollowed out", format_count(r.hollowed as u64));
        }
        if r.block_entities > 0 {
            theme::kv(ui, "Containers, signs… kept", format_count(r.block_entities as u64));
        }
        if r.dropped_entities > 0 {
            ui.label(
                RichText::new(format!(
                    "{}  {} entities not copied (item frames, armour stands…)",
                    icons::WARNING,
                    format_count(r.dropped_entities as u64)
                ))
                .color(color::WARNING)
                .size(12.0),
            );
        }
        if r.uncovered_octants > 0 {
            ui.label(
                RichText::new(format!("{}  Some small gaps could not be closed: check the preview.", icons::WARNING))
                    .color(color::WARNING)
                    .size(12.0),
            );
        }
    });
}

fn result_card(ui: &mut egui::Ui, cx: &mut PageContext, outcome: Option<&Outcome>, running: bool) {
    let Some(doc) = cx.doc else { return };
    theme::card(ui, |ui| {
        let Some(o) = outcome else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(if running { "Analyzing…" } else { "…" }).color(color::TEXT_DIM));
            });
            return;
        };
        let fraction = o.removed_count as f32 / o.total.max(1) as f32;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{} blocks removed", format_count(o.removed_count as u64))).size(20.0).strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{:.1}%", fraction * 100.0)).color(color::TEXT_DIM));
            });
        });
        theme::meter(ui, fraction, color::ACCENT);
        ui.add_space(4.0);
        theme::kv(ui, "Blocks kept", format_count((o.total - o.removed_count) as u64));
        theme::kv(ui, "Saved", format!("≈ {} stacks", format_count(o.removed_count.div_ceil(64) as u64)));
        if let Some(a) = &o.analysis {
            if let Some(y) = a.ground_y {
                theme::kv(ui, "Ground around", format!("Y {y}"));
            }
            if a.pockets > 0 {
                theme::kv(
                    ui,
                    "Sealed cavities kept",
                    format!("{} of {}", format_count(a.pockets_kept as u64), format_count(a.pockets as u64)),
                );
            }
        }
        if let Some(i) = &o.interiors {
            let zones = &i.analysis.zones;
            let count = |f: &dyn Fn(usize) -> bool| (0..zones.len()).filter(|&z| f(z)).count() as u64;
            theme::kv(
                ui,
                "Zones emptied",
                format!("{} of {}", format_count(count(&|z| i.included[z])), format_count(zones.len() as u64)),
            );
            let unsure = count(&|z| !zones[z].is_sure());
            if unsure > 0 {
                theme::kv(
                    ui,
                    "Unsure zones included",
                    format!(
                        "{} of {}",
                        format_count(count(&|z| !zones[z].is_sure() && i.included[z])),
                        format_count(unsure)
                    ),
                );
            }
            if !i.analysis.halls.is_empty() {
                theme::kv(ui, "Open halls kept", format_count(i.analysis.halls.len() as u64));
            }
            if i.entities_removed > 0 {
                theme::kv(ui, "Entities removed (frames, stands…)", format_count(i.entities_removed as u64));
            }
        }
        if o.per_state.is_empty() {
            return;
        }
        ui.add_space(6.0);
        ui.label(RichText::new("Most removed").color(color::TEXT_DIM).size(12.0));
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
                RichText::new(format!("and {} more", o.per_state.len() - TOP_TYPES))
                    .color(color::TEXT_FAINT)
                    .size(12.0),
            );
        }
    });
}
