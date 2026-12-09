//! User preferences persisted between sessions (eframe storage).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const MAX_RECENT: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub recent_files: Vec<PathBuf>,
    /// When each recent file was last opened (ms since the epoch).
    pub recent_opened: std::collections::BTreeMap<PathBuf, i64>,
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
    /// Look for a new release at start-up.
    pub check_updates: bool,
    /// Replace rules saved by the user: (name, rules).
    pub replace_presets: Vec<(String, litestudio_substitute::Config)>,
    /// Where works, projects and statistics are kept (`None`: the default
    /// `Documents/Survivatica`).
    pub data_dir: Option<PathBuf>,
    /// `.litematic` files open with this executable (set from Settings; set
    /// again at start-up when the executable moved).
    pub associated_exe: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            recent_files: Vec::new(),
            recent_opened: Default::default(),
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
            check_updates: true,
            replace_presets: Vec::new(),
            data_dir: None,
            associated_exe: None,
        }
    }
}

impl Settings {
    pub const KEY: &'static str = "litestudio-settings";

    /// Values in range whatever the saved file holds (hand-edited, older
    /// versions...): the interface scale goes straight to the zoom factor.
    pub fn sanitized(mut self) -> Self {
        let clamp = |v: f32, lo: f32, hi: f32, default: f32| if v.is_finite() { v.clamp(lo, hi) } else { default };
        let d = Self::default();
        self.ui_scale = clamp(self.ui_scale, 0.75, 1.75, d.ui_scale);
        self.fov_degrees = clamp(self.fov_degrees, 40.0, 100.0, d.fov_degrees);
        self.mouse_sensitivity = clamp(self.mouse_sensitivity, 0.2, 3.0, d.mouse_sensitivity);
        self.ambient_occlusion = clamp(self.ambient_occlusion, 0.0, 1.0, d.ambient_occlusion);
        self.split_capacity = self.split_capacity.max(2);
        self.split_max_span = self.split_max_span.map(|s| s.clamp(8, 512));
        self.recent_files.truncate(MAX_RECENT);
        self
    }

    pub fn push_recent(&mut self, path: PathBuf) {
        self.recent_files.retain(|p| p != &path);
        self.recent_opened.insert(path.clone(), litestudio_store::now_ms());
        self.recent_files.insert(0, path);
        self.recent_files.truncate(MAX_RECENT);
        let kept = &self.recent_files;
        self.recent_opened.retain(|p, _| kept.contains(p));
    }

    pub fn forget_recent(&mut self, path: &std::path::Path) {
        self.recent_files.retain(|p| p != path);
        self.recent_opened.remove(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_values_are_brought_back_in_range() {
        let s = Settings { ui_scale: 0.0, fov_degrees: f32::NAN, split_capacity: 0, ..Settings::default() }.sanitized();
        assert_eq!(s.ui_scale, 0.75);
        assert_eq!(s.fov_degrees, Settings::default().fov_degrees);
        assert_eq!(s.split_capacity, 2);
    }

    #[test]
    fn recent_files_are_deduplicated_and_bounded() {
        let mut s = Settings::default();
        for i in 0..12 {
            s.push_recent(PathBuf::from(format!("{i}.litematic")));
        }
        s.push_recent(PathBuf::from("5.litematic"));
        assert_eq!(s.recent_files.len(), MAX_RECENT);
        assert_eq!(s.recent_files[0], PathBuf::from("5.litematic"));
        assert_eq!(s.recent_files.iter().filter(|p| p.ends_with("5.litematic")).count(), 1);
    }
}
