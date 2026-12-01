//! Minecraft resources (textures, models, icons) used by the viewer.
//!
//! Nothing from Mojang is bundled: textures come from a client jar found on
//! disk (Minecraft launcher, Prism…), chosen by the user, or downloaded from
//! Mojang's servers on request. Resource packs can be layered on top.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use litestudio_assets::ResourcePacks;
use litestudio_assets::install::{self, Installation};
use litestudio_schematic::BlockState;

use crate::jobs::Job;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// No textures: flat colours.
    Flat,
    Loading,
    Ready,
    Failed(String),
}

pub struct Resources {
    pub packs: Option<Arc<ResourcePacks>>,
    pub sources: Vec<PathBuf>,
    pub status: Status,
    /// Bumped whenever `packs` changes, so documents can re-bake.
    pub generation: u64,
    pub installations: Vec<Installation>,
    pub versions: Option<Vec<String>>,
    load: Option<Job<(Vec<PathBuf>, Arc<ResourcePacks>)>>,
    detect: Option<Job<Vec<Installation>>>,
    versions_job: Option<Job<Vec<String>>>,
    pub download: Option<Job<PathBuf>>,
    pub icons: IconCache,
    /// Survivatica's logo.
    pub logo: egui::TextureHandle,
}

/// What happened while polling, for the shell to react to.
pub enum Event {
    Loaded,
    Failed(String),
    Downloaded(PathBuf),
}

impl Resources {
    /// Start with the configured sources, or the newest detected client if none.
    pub fn new(ctx: &egui::Context, sources: Vec<PathBuf>) -> Self {
        let mut r = Self {
            packs: None,
            sources: Vec::new(),
            status: Status::Flat,
            generation: 0,
            installations: Vec::new(),
            versions: None,
            load: None,
            detect: Some(Job::spawn("Recherche de Minecraft", ctx, |_| Ok(install::detect_installations()))),
            versions_job: None,
            download: None,
            icons: IconCache::new(ctx),
            logo: crate::branding::logo_texture(ctx),
        };
        if !sources.is_empty() {
            r.load(ctx, sources);
        }
        r
    }

    pub fn load(&mut self, ctx: &egui::Context, sources: Vec<PathBuf>) {
        self.status = Status::Loading;
        self.load = Some(Job::spawn("Chargement des textures", ctx, move |_| {
            let packs = ResourcePacks::open(&sources).map_err(|e| e.to_string())?;
            Ok((sources, Arc::new(packs)))
        }));
    }

    pub fn use_flat_colours(&mut self) {
        self.packs = None;
        self.sources.clear();
        self.status = Status::Flat;
        self.generation += 1;
        self.icons.set_packs(None);
    }

    pub fn refresh_versions(&mut self, ctx: &egui::Context) {
        if self.versions_job.is_none() {
            self.versions_job = Some(Job::spawn("Versions Minecraft", ctx, |_| {
                install::list_release_versions().map_err(|e| e.to_string())
            }));
        }
    }

    pub fn start_download(&mut self, ctx: &egui::Context, version: String) {
        if self.download.is_none() {
            self.download = Some(Job::spawn(format!("Téléchargement de Minecraft {version}"), ctx, move |job| {
                install::download_client(&version, &|p| job.set_progress(p), job.cancel_flag())
                    .map_err(|e| e.to_string())
            }));
        }
    }

    pub fn busy_label(&self) -> Option<(&str, f32)> {
        if let Some(j) = &self.download {
            return Some((&j.label, j.progress()));
        }
        self.load.as_ref().map(|j| (j.label.as_str(), -1.0))
    }

    pub fn poll(&mut self, ctx: &egui::Context, auto_detect: bool) -> Vec<Event> {
        let mut events = Vec::new();
        if let Some(r) = self.detect.as_mut().and_then(Job::poll) {
            self.detect = None;
            self.installations = r.unwrap_or_default();
            // First run: use the newest client found, if any.
            if auto_detect
                && self.sources.is_empty()
                && self.load.is_none()
                && let Some(i) = self.installations.first()
            {
                self.load(ctx, vec![i.jar.clone()]);
            }
        }
        if let Some(r) = self.versions_job.as_mut().and_then(Job::poll) {
            self.versions_job = None;
            match r {
                Ok(v) => self.versions = Some(v),
                Err(e) => events.push(Event::Failed(format!("Liste des versions indisponible : {e}"))),
            }
        }
        if let Some(r) = self.download.as_mut().and_then(Job::poll) {
            self.download = None;
            match r {
                Ok(jar) => {
                    self.installations = install::detect_installations();
                    events.push(Event::Downloaded(jar.clone()));
                    // The new client replaces the current one; resource packs stay.
                    let packs = self.sources.iter().skip(1).cloned();
                    let sources: Vec<PathBuf> = std::iter::once(jar).chain(packs).collect();
                    self.load(ctx, sources);
                }
                Err(e) => events.push(Event::Failed(format!("Téléchargement impossible : {e}"))),
            }
        }
        if let Some(r) = self.load.as_mut().and_then(Job::poll) {
            self.load = None;
            match r {
                Ok((sources, packs)) => {
                    self.sources = sources;
                    self.icons.set_packs(Some(packs.clone()));
                    self.packs = Some(packs);
                    self.status = Status::Ready;
                    self.generation += 1;
                    events.push(Event::Loaded);
                }
                Err(e) => {
                    self.status = Status::Failed(e.clone());
                    events.push(Event::Failed(format!("Textures non chargées : {e}")));
                }
            }
        }
        self.icons.poll(ctx);
        events
    }

    /// Human description of the current source ("Minecraft 1.21.11 (Prism Launcher)").
    pub fn describe(&self) -> String {
        match &self.status {
            Status::Flat => "Couleurs unies (aucune ressource Minecraft)".into(),
            Status::Loading => "Chargement…".into(),
            Status::Failed(e) => format!("Erreur : {e}"),
            Status::Ready => {
                let first = self.sources.first();
                let known = first.and_then(|p| self.installations.iter().find(|i| &i.jar == p));
                match (known, first) {
                    (Some(i), _) => format!("Minecraft {} ({})", i.version, i.source),
                    (None, Some(p)) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    _ => String::new(),
                }
            }
        }
    }
}

/// What an icon shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IconKey {
    /// Inventory icon of an item, e.g. `minecraft:oak_stairs`.
    Item(String),
    /// Icon of a placed block state (falls back to its item).
    Block(BlockState),
}

const ICON_PX: u32 = 32;

/// Inventory-style icons generated on worker threads and uploaded to egui.
pub struct IconCache {
    packs: Option<Arc<ResourcePacks>>,
    generation: u64,
    textures: HashMap<IconKey, Option<TextureHandle>>,
    pending: HashSet<IconKey>,
    tx: Sender<(u64, IconKey, Option<litestudio_mesh::model::Image>)>,
    rx: Receiver<(u64, IconKey, Option<litestudio_mesh::model::Image>)>,
    ctx: egui::Context,
}

impl IconCache {
    fn new(ctx: &egui::Context) -> Self {
        let (tx, rx) = channel();
        Self { packs: None, generation: 0, textures: HashMap::new(), pending: HashSet::new(), tx, rx, ctx: ctx.clone() }
    }

    fn set_packs(&mut self, packs: Option<Arc<ResourcePacks>>) {
        self.packs = packs;
        self.generation += 1;
        self.textures.clear();
        self.pending.clear();
    }

    /// The icon if ready; schedules it otherwise. `None` while loading or
    /// without resources (callers draw a colour swatch instead).
    pub fn get(&mut self, key: &IconKey) -> Option<TextureHandle> {
        if let Some(t) = self.textures.get(key) {
            return t.clone();
        }
        let packs = self.packs.clone()?;
        if self.pending.insert(key.clone()) {
            let (tx, key, generation, ctx) = (self.tx.clone(), key.clone(), self.generation, self.ctx.clone());
            rayon::spawn(move || {
                let img = match &key {
                    IconKey::Item(id) => litestudio_assets::item_icon(&packs, id, ICON_PX),
                    IconKey::Block(state) => litestudio_assets::block_icon(&packs, state, ICON_PX)
                        .or_else(|| litestudio_assets::item_icon(&packs, state.id(), ICON_PX)),
                };
                let _ = tx.send((generation, key, img));
                ctx.request_repaint();
            });
        }
        None
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((generation, key, img)) = self.rx.try_recv() {
            if generation != self.generation {
                continue;
            }
            self.pending.remove(&key);
            let tex = img.map(|img| {
                let color = ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.pixels);
                ctx.load_texture(format!("icon:{key:?}"), color, TextureOptions::NEAREST)
            });
            self.textures.insert(key, tex);
        }
    }
}
