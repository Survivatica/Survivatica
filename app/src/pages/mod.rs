//! Pages and tool panels. They never mutate the app directly: they read a
//! [`PageContext`] and push [`Action`]s that the shell applies afterwards.

pub mod home;
mod inspect;
mod progress;
mod prune;
mod replace;
mod settings;
mod split;

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;
use eframe::egui_wgpu::RenderState;
use litestudio_mesh::VisibilityFilter;
use litestudio_schematic::{BlockBox, BlockState, Structure};

pub use inspect::InspectTool;
pub use progress::ProgressTool;
pub use prune::PruneTool;
pub use replace::{PREVIEW_LABEL as REPLACE_PREVIEW, ReplacePage, apply_mapping};
pub use settings::SettingsWindow;
pub use split::SplitTool;

use crate::document::Document;
use crate::notifications::Level;
use crate::resources::Resources;
use crate::settings::Settings;
use crate::viewport::Viewport3d;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Inspect,
    Replace,
    Prune,
    Split,
    Progress,
}

impl Page {
    /// The page's icon: the same in the rail, the panel heading and the home page.
    pub fn icon(self) -> &'static str {
        match self {
            Page::Home => crate::icons::HOUSE,
            Page::Inspect => crate::icons::CUBE,
            Page::Prune => crate::icons::BROOM,
            Page::Replace => crate::icons::SWAP,
            Page::Progress => crate::icons::FLAG_CHECKERED,
            Page::Split => crate::icons::SCISSORS,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Page::Home => "Accueil",
            Page::Inspect => "Inspecteur",
            Page::Replace => "Remplacer et simplifier",
            Page::Prune => "Nettoyer",
            Page::Split => "Découpage survie",
            Page::Progress => "Avancement",
        }
    }
}

pub enum Action {
    OpenDialog,
    Open(PathBuf),
    ForgetRecent(PathBuf),
    Navigate(Page),
    Notify(Level, String),
    /// Replace the document content (undoable).
    Edit {
        label: String,
        structure: Arc<Structure>,
    },
    Undo,
    Redo,
    /// Show another structure instead of the document, or go back (`None`).
    Preview(Option<(String, Arc<Structure>)>),
    /// Save the current content as a new .litematic.
    ExportDialog,
    OpenSettings,
    /// Find blocks in the build, zone by zone, in the 3D view.
    Locate(crate::locator::LocateRequest),
}

/// Visibility restrictions coming from different tools, combined into one
/// [`VisibilityFilter`] for the viewport and shown as chips in the status bar.
/// Each kind can hold several entries (several blocks, several regions): a
/// block is shown when it matches any entry of each kind in use.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ViewFilters {
    /// Layer view: hide blocks above this Y.
    pub layer: Option<i32>,
    /// (label, boxes): only show inside these boxes.
    pub regions: Vec<(String, Arc<[BlockBox]>)>,
    /// (label, palette mask): only show these block states.
    pub blocks: Vec<(String, Arc<[bool]>)>,
}

impl ViewFilters {
    pub fn to_filter(&self) -> VisibilityFilter {
        let regions = (!self.regions.is_empty())
            .then(|| self.regions.iter().flat_map(|(_, b)| b.iter().copied()).collect::<Vec<_>>().into());
        let states = (!self.blocks.is_empty()).then(|| {
            let len = self.blocks.iter().map(|(_, m)| m.len()).max().unwrap_or(0);
            let mask: Vec<bool> =
                (0..len).map(|i| self.blocks.iter().any(|(_, m)| m.get(i).copied().unwrap_or(false))).collect();
            mask.into()
        });
        VisibilityFilter { y_max: self.layer, regions, states }
    }

    /// Add the region entry `label`, or remove it if present.
    pub fn toggle_region(&mut self, label: &str, boxes: Arc<[BlockBox]>) {
        if let Some(i) = self.regions.iter().position(|(l, _)| l == label) {
            self.regions.remove(i);
        } else {
            self.regions.push((label.to_owned(), boxes));
        }
    }

    /// Label of the filter entry showing every state of block `id`.
    pub fn block_type_label(id: &str) -> String {
        format!("Bloc {}", id.split_once(':').map_or(id, |(_, n)| n))
    }

    /// Show only block type `id` (every state of it) too, or stop showing it.
    /// Returns true when it is now shown.
    pub fn toggle_block_type(&mut self, palette: &[BlockState], id: &str) -> bool {
        let label = Self::block_type_label(id);
        if let Some(i) = self.blocks.iter().position(|(l, _)| *l == label) {
            self.blocks.remove(i);
            return false;
        }
        let mask: Vec<bool> = palette.iter().map(|b| b.id() == id).collect();
        self.blocks.push((label, mask.into()));
        true
    }

    pub fn shows_block_type(&self, id: &str) -> bool {
        let label = Self::block_type_label(id);
        self.blocks.iter().any(|(l, _)| *l == label)
    }

    /// Add the block entry `label`, or remove it if present.
    #[cfg(test)]
    pub fn toggle_blocks(&mut self, label: &str, mask: Arc<[bool]>) {
        if let Some(i) = self.blocks.iter().position(|(l, _)| l == label) {
            self.blocks.remove(i);
        } else {
            self.blocks.push((label.to_owned(), mask));
        }
    }

    /// Replace (or remove with `None`) the region entry whose label starts with `prefix`.
    pub fn set_region_entry(&mut self, prefix: &str, entry: Option<(String, Arc<[BlockBox]>)>) {
        let at = self.regions.iter().position(|(l, _)| l.starts_with(prefix));
        match (at, entry) {
            (Some(i), Some(e)) => {
                if self.regions[i] != e {
                    self.regions[i] = e;
                }
            }
            (Some(i), None) => {
                self.regions.remove(i);
            }
            (None, Some(e)) => self.regions.push(e),
            (None, None) => {}
        }
    }

    pub fn has_region_entry(&self, prefix: &str) -> bool {
        self.regions.iter().any(|(l, _)| l.starts_with(prefix))
    }
}

pub struct PageContext<'a> {
    pub ctx: egui::Context,
    pub doc: Option<&'a Document>,
    /// A document is loading or a view is being rebuilt.
    pub busy: bool,
    pub viewport: &'a mut Viewport3d,
    pub filters: &'a mut ViewFilters,
    pub gpu: &'a RenderState,
    pub settings: &'a mut Settings,
    pub resources: &'a mut Resources,
    pub actions: &'a mut Vec<Action>,
}

impl PageContext<'_> {
    pub fn push(&mut self, action: Action) {
        self.actions.push(action);
    }

    pub fn notify(&mut self, level: Level, text: impl Into<String>) {
        self.actions.push(Action::Notify(level, text.into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::IVec3;

    #[test]
    fn filters_combine_their_entries() {
        let mut f = ViewFilters::default();
        assert_eq!(f.to_filter(), VisibilityFilter::default());
        f.toggle_blocks("a", Arc::from(vec![false, true, false]));
        f.toggle_blocks("b", Arc::from(vec![false, false, true]));
        assert_eq!(f.to_filter().states.as_deref(), Some(&[false, true, true][..]));
        f.toggle_blocks("a", Arc::from(vec![]));
        assert_eq!(f.blocks.len(), 1);
        let b1 = BlockBox::new(IVec3::ZERO, IVec3::ONE);
        let b2 = BlockBox::new(IVec3::ONE, IVec3::splat(2));
        f.toggle_region("r1", Arc::from(vec![b1]));
        f.set_region_entry("Sélection", Some(("Sélection (1)".into(), Arc::from(vec![b2]))));
        assert_eq!(f.to_filter().regions.as_deref(), Some(&[b1, b2][..]));
        f.set_region_entry("Sélection", None);
        assert_eq!(f.regions.len(), 1);
    }
}
