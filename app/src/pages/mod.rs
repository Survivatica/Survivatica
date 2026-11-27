//! Pages and tool panels. They never mutate the app directly: they read a
//! [`PageContext`] and push [`Action`]s that the shell applies afterwards.

pub mod home;
mod inspect;
mod progress;
mod replace;
mod settings;
mod split;

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;
use eframe::egui_wgpu::RenderState;
use litestudio_mesh::VisibilityFilter;
use litestudio_schematic::{BlockBox, Structure};

pub use inspect::InspectTool;
pub use progress::ProgressTool;
pub use replace::ReplaceTool;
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
    Split,
    Progress,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Home => "Accueil",
            Page::Inspect => "Inspecteur",
            Page::Replace => "Remplacer des blocs",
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
}

/// Visibility restrictions coming from different tools, combined into one
/// [`VisibilityFilter`] for the viewport and shown as chips in the status bar.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ViewFilters {
    /// Layer view: hide blocks above this Y.
    pub layer: Option<i32>,
    /// (label, boxes): only show inside these boxes.
    pub regions: Option<(String, Arc<[BlockBox]>)>,
    /// (label, palette mask): only show these block states.
    pub blocks: Option<(String, Arc<[bool]>)>,
}

impl ViewFilters {
    pub fn to_filter(&self) -> VisibilityFilter {
        VisibilityFilter {
            y_max: self.layer,
            regions: self.regions.as_ref().map(|(_, b)| b.clone()),
            states: self.blocks.as_ref().map(|(_, m)| m.clone()),
        }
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
