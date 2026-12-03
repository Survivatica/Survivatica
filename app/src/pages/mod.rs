//! Pages and tool panels. They never mutate the app directly: they read a
//! [`PageContext`] and push [`Action`]s that the shell applies afterwards.

pub mod home;
mod inspect;
mod progress;
mod projects;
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
#[cfg(test)]
pub use progress::ViewMode;
pub use progress::legacy_journal_path;
pub use projects::ProjectsPage;
pub use prune::PruneTool;
pub use replace::{PREVIEW_LABEL as REPLACE_PREVIEW, ReplacePage, apply_mapping};
pub use settings::{SHORTCUTS, SettingsPage, SettingsSection};
pub use split::SplitTool;

use crate::document::Document;
use crate::library::Library;
use crate::notifications::Level;
use crate::resources::Resources;
use crate::settings::Settings;
use crate::viewport::Viewport3d;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Projects,
    Inspect,
    Replace,
    Prune,
    Split,
    Progress,
    Settings,
}

impl Page {
    /// Every page, in the rail's order.
    /// Pages reached with Ctrl+1…7, in the rail's order: home, the tools for
    /// the open schematic, then projects.
    pub const ALL: [Page; 7] =
        [Page::Home, Page::Inspect, Page::Prune, Page::Replace, Page::Progress, Page::Split, Page::Projects];

    /// The tools working on the open schematic, in the order of the workflow.
    pub const TOOLS: [Page; 5] = [Page::Inspect, Page::Prune, Page::Replace, Page::Progress, Page::Split];

    /// Shown without an open schematic.
    pub fn standalone(self) -> bool {
        matches!(self, Page::Home | Page::Projects | Page::Settings)
    }

    /// The page's icon: the same in the rail, the panel heading and the home page.
    pub fn icon(self) -> &'static str {
        match self {
            Page::Home => crate::icons::HOUSE,
            Page::Projects => crate::icons::KANBAN,
            Page::Settings => crate::icons::GEAR,
            Page::Inspect => crate::icons::CUBE,
            Page::Prune => crate::icons::BROOM,
            Page::Replace => crate::icons::SWAP,
            Page::Progress => crate::icons::FLAG_CHECKERED,
            Page::Split => crate::icons::SCISSORS,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Page::Home => "Home",
            Page::Projects => "Projects",
            Page::Settings => "Settings",
            Page::Inspect => "Inspector",
            Page::Replace => "Replace & simplify",
            Page::Prune => "Clean up",
            Page::Split => "Split",
            Page::Progress => "Progress",
        }
    }
}

pub enum Action {
    OpenDialog,
    Open(PathBuf),
    ForgetRecent(PathBuf),
    Navigate(Page),
    Notify(Level, String),
    /// Replace the document content (undoable). `kind` names the tool, for
    /// the history and the statistics.
    Edit {
        label: String,
        kind: &'static str,
        structure: Arc<Structure>,
    },
    /// Save the document and its whole history in the data folder.
    SaveWork,
    /// Open a saved work (by id).
    OpenWork(String),
    /// Delete a saved work and its files.
    DeleteWork(String),
    /// Record something in the local statistics.
    LogEvent(&'static str, serde_json::Value),
    /// Export, then follow the exported schematic as a project.
    ExportAndStartProject,
    /// Follow the open schematic as a project.
    NewProjectFromDoc,
    /// Follow a detected placement (by key) as a project, or never ask again.
    TrackDetected(String),
    IgnoreDetected(String),
    /// Save a project's editable fields (name, status, colour, notes).
    SaveProject(Box<litestudio_store::Project>),
    /// Back to the colour picked from the preview.
    AutoColor(String),
    DeleteProject(String),
    Unlink(String),
    ReadNow(String),
    /// Open a project's schematic in the viewer.
    OpenProject(String),
    /// Show a project's dashboard.
    ShowProject(String),
    /// Open a project and show what is left to build, read from its world.
    ShowRemaining(String),
    /// Start a project from the open schematic, at this place in a world.
    FollowAsProject(Box<litestudio_store::Link>),
    SaveSession(litestudio_store::Session),
    AddSession(String, litestudio_store::Session),
    HideSession(i64, bool),
    Undo,
    Redo,
    /// Go this many steps back (negative) or forward in the history.
    Jump(isize),
    /// Show another structure instead of the document, or go back (`None`).
    Preview(Option<(String, Arc<Structure>)>),
    /// A preview whose palette entries from `tint_from` on are drawn
    /// tinted by `color` (sRGB).
    PreviewTinted {
        label: String,
        structure: Arc<Structure>,
        tint_from: u32,
        color: [u8; 3],
    },
    /// Save the current content as a new .litematic.
    ExportDialog,
    /// The settings page, at a section if given.
    OpenSettings(Option<SettingsSection>),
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
    /// (label, block id): only show blocks of these types. Ids, not palette
    /// indices: the palette changes with edits, undo and previews.
    pub blocks: Vec<(String, String)>,
}

impl ViewFilters {
    /// The filter for a view whose blocks use `palette`.
    pub fn to_filter(&self, palette: &[BlockState]) -> VisibilityFilter {
        let regions = (!self.regions.is_empty())
            .then(|| self.regions.iter().flat_map(|(_, b)| b.iter().copied()).collect::<Vec<_>>().into());
        let states = (!self.blocks.is_empty()).then(|| {
            let mask: Vec<bool> = palette.iter().map(|b| self.blocks.iter().any(|(_, id)| id == b.id())).collect();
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

    /// Show only block type `id` (every state of it) too, or stop showing it.
    /// Returns true when it is now shown.
    pub fn toggle_block_type(&mut self, id: &str) -> bool {
        if let Some(i) = self.blocks.iter().position(|(_, b)| b == id) {
            self.blocks.remove(i);
            return false;
        }
        self.blocks.push((format!("Block {}", short_id(id)), id.to_owned()));
        true
    }

    pub fn shows_block_type(&self, id: &str) -> bool {
        self.blocks.iter().any(|(_, b)| b == id)
    }

    /// Stop showing only block type `id`.
    pub fn remove_block_type(&mut self, id: &str) {
        self.blocks.retain(|(_, b)| b != id);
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

/// Id of the search field of the page shown (Ctrl+F focuses it). One page
/// is shown at a time, so they can share it.
pub fn search_id() -> egui::Id {
    egui::Id::unique("page-search")
}

/// A block id without its namespace for vanilla blocks (`oak_slab`), with it
/// for modded ones (`create:shaft`), as shown everywhere in the interface.
pub fn short_id(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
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
    pub library: &'a Library,
    pub tracker: &'a crate::tracker::Tracker,
    pub thumbnails: &'a mut crate::thumbnails::Thumbnails,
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
        let palette = [BlockState::air(), BlockState::simple("minecraft:stone"), BlockState::simple("minecraft:dirt")];
        let mut f = ViewFilters::default();
        assert_eq!(f.to_filter(&palette), VisibilityFilter::default());
        assert!(f.toggle_block_type("minecraft:stone"));
        assert!(f.toggle_block_type("minecraft:dirt"));
        assert_eq!(f.to_filter(&palette).states.as_deref(), Some(&[false, true, true][..]));
        assert!(!f.toggle_block_type("minecraft:stone"));
        assert_eq!(f.blocks.len(), 1);
        let b1 = BlockBox::new(IVec3::ZERO, IVec3::ONE);
        let b2 = BlockBox::new(IVec3::ONE, IVec3::splat(2));
        f.toggle_region("r1", Arc::from(vec![b1]));
        f.set_region_entry("Selection", Some(("Selection (1)".into(), Arc::from(vec![b2]))));
        assert_eq!(f.to_filter(&palette).regions.as_deref(), Some(&[b1, b2][..]));
        f.set_region_entry("Selection", None);
        assert_eq!(f.regions.len(), 1);
    }

    #[test]
    fn block_filters_follow_palette_changes() {
        // An edit or a preview reorders the palette: the filter must still
        // show the same block type.
        let mut f = ViewFilters::default();
        f.toggle_block_type("minecraft:dirt");
        let before = [BlockState::air(), BlockState::simple("minecraft:dirt"), BlockState::simple("minecraft:stone")];
        let after = [BlockState::air(), BlockState::simple("minecraft:stone"), BlockState::simple("minecraft:dirt")];
        assert_eq!(f.to_filter(&before).states.as_deref(), Some(&[false, true, false][..]));
        assert_eq!(f.to_filter(&after).states.as_deref(), Some(&[false, false, true][..]));
        assert!(f.shows_block_type("minecraft:dirt"));
        assert_eq!(f.blocks[0].0, "Block dirt");
        f.remove_block_type("minecraft:dirt");
        assert!(f.blocks.is_empty());
    }

    #[test]
    fn short_ids_keep_modded_namespaces() {
        assert_eq!(short_id("minecraft:oak_slab"), "oak_slab");
        assert_eq!(short_id("create:shaft"), "create:shaft");
        assert_eq!(short_id("stone"), "stone");
    }
}
