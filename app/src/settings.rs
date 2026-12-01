//! User preferences persisted between sessions (eframe storage).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const MAX_RECENT: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub recent_files: Vec<PathBuf>,
    /// Client jar then resource packs (later ones override earlier ones).
    /// Empty = use the newest Minecraft installation found.
    pub resource_sources: Vec<PathBuf>,
    /// Use flat colours even when textures are available.
    pub flat_colours: bool,
    pub ambient_occlusion: f32,
    pub fog: bool,
    pub fov_degrees: f32,
    pub mouse_sensitivity: f32,
    pub ui_scale: f32,
    pub split_capacity: u32,
    pub split_max_span: Option<u32>,
    pub split_fluids_as_buckets: bool,
    /// Split into floors instead of walkable sectors.
    pub split_floors: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            recent_files: Vec::new(),
            resource_sources: Vec::new(),
            flat_colours: false,
            ambient_occlusion: 1.0,
            fog: true,
            fov_degrees: 60.0,
            mouse_sensitivity: 1.0,
            ui_scale: 1.0,
            split_capacity: litestudio_materials::SHULKER_CAPACITY_SLOTS,
            split_max_span: None,
            split_fluids_as_buckets: false,
            split_floors: false,
        }
    }
}

impl Settings {
    pub const KEY: &'static str = "litestudio-settings";

    pub fn push_recent(&mut self, path: PathBuf) {
        self.recent_files.retain(|p| p != &path);
        self.recent_files.insert(0, path);
        self.recent_files.truncate(MAX_RECENT);
    }
}
