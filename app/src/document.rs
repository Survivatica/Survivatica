//! An opened schematic: its current content, the derived 3D view, and the
//! edit history.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use litestudio_assets::ResourcePacks;
use litestudio_mesh::{RenderPalette, VoxelWorld};
use litestudio_schematic::{BlockBox, Litematic, Structure};

use crate::jobs::JobHandle;

#[derive(Debug, Clone)]
pub struct SourceRegion {
    pub name: String,
    pub bounds: BlockBox,
    pub blocks: usize,
}

/// What the viewport draws for a structure: chunked voxels + baked palette.
#[derive(Clone)]
pub struct DocView {
    pub structure: Arc<Structure>,
    pub world: Arc<VoxelWorld>,
    pub palette: Arc<RenderPalette>,
    /// (palette index, count), most common first.
    pub block_counts: Arc<Vec<(u32, u64)>>,
    /// Resource generation the palette was baked with.
    pub resources: u64,
}

impl DocView {
    pub fn build(structure: Arc<Structure>, packs: Option<&ResourcePacks>, resources: u64) -> Result<Self, String> {
        Self::build_tinted(structure, packs, resources, None)
    }

    /// Like [`DocView::build`], with the palette entries from `tint.0` on
    /// drawn tinted by `tint.1` (sRGB), e.g. blocks not built yet.
    pub fn build_tinted(
        structure: Arc<Structure>,
        packs: Option<&ResourcePacks>,
        resources: u64,
        tint: Option<(u32, [u8; 3])>,
    ) -> Result<Self, String> {
        if structure.palette.len() > usize::from(u16::MAX) {
            return Err("palette too large for the viewer (more than 65,535 states)".into());
        }
        let world = VoxelWorld::from_structure(&structure);
        let mut baked = match packs {
            Some(p) => litestudio_assets::bake_palette(p, &structure.palette),
            None => litestudio_mesh::appearance::flat_palette(&structure.palette),
        };
        if let Some((from, color)) = tint {
            baked.tint_entries(from as usize, color);
        }
        let palette = RenderPalette::new(&structure.palette, baked);
        let mut counts = vec![0u64; structure.palette.len()];
        for &s in &structure.states {
            counts[s as usize] += 1;
        }
        let mut block_counts: Vec<(u32, u64)> =
            counts.into_iter().enumerate().filter(|&(_, c)| c > 0).map(|(i, c)| (i as u32, c)).collect();
        block_counts.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        Ok(Self {
            structure,
            world: Arc::new(world),
            palette: Arc::new(palette),
            block_counts: Arc::new(block_counts),
            resources,
        })
    }
}

/// A temporary view shown instead of the document (e.g. "what is left to build").
pub struct Preview {
    pub label: String,
    pub view: DocView,
}

struct Snapshot {
    label: String,
    structure: Arc<Structure>,
}

pub struct Document {
    /// Unique per opened file: background results carry it, so a result
    /// computed for one document is never applied to another.
    pub id: u64,
    pub path: PathBuf,
    pub regions: Vec<SourceRegion>,
    pub view: DocView,
    pub preview: Option<Preview>,
    pub load_time: Duration,
    /// Increments on every change of content (edit, undo, redo).
    pub revision: u64,
    /// Content of the file on disk (loaded or last exported).
    saved: Arc<Structure>,
    /// Blocks when the file was opened.
    pub opened_blocks: usize,
    undo: VecDeque<Snapshot>,
    redo: Vec<Snapshot>,
}

/// Keep at most this many undo steps…
const MAX_HISTORY: usize = 30;
/// …and about this much memory for them (each step is a whole structure).
const MAX_HISTORY_BYTES: usize = 1 << 30;

/// Approximate memory of a structure: 16 bytes per block plus extras.
fn approx_bytes(s: &Structure) -> usize {
    s.positions.len() * 16 + s.tile_entities.len() * 256
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl Document {
    pub fn load(path: &Path, packs: Option<&ResourcePacks>, resources: u64, job: &JobHandle) -> Result<Self, String> {
        let t = Instant::now();
        let lit = Litematic::read(path).map_err(|e| format!("couldn't read the file: {e}"))?;
        job.set_progress(0.4);
        let regions = lit
            .regions
            .iter()
            .map(|r| SourceRegion { name: r.name.clone(), bounds: r.bounds(), blocks: r.non_air_count() })
            .collect();
        let structure = Structure::from_litematic(&lit).map_err(|e| e.to_string())?;
        drop(lit);
        job.set_progress(0.6);
        if job.is_cancelled() {
            return Err("loading cancelled".into());
        }
        let structure = Arc::new(structure);
        let view = DocView::build(structure.clone(), packs, resources)?;
        job.set_progress(1.0);
        Ok(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            opened_blocks: structure.block_count(),
            saved: structure,
            path: path.to_owned(),
            regions,
            view,
            preview: None,
            load_time: t.elapsed(),
            revision: 0,
            undo: VecDeque::new(),
            redo: Vec::new(),
        })
    }

    pub fn structure(&self) -> &Arc<Structure> {
        &self.view.structure
    }

    /// The content differs from the file on disk (undoing back to it makes
    /// the document clean again).
    pub fn is_dirty(&self) -> bool {
        !Arc::ptr_eq(&self.saved, self.structure())
    }

    /// `structure` was written to `path`: it is the file's content now. If
    /// the document changed while it was written, it stays dirty.
    pub fn mark_saved(&mut self, path: PathBuf, structure: Arc<Structure>) {
        self.path = path;
        self.saved = structure;
    }

    /// What the viewport shows: the preview if any, else the document.
    pub fn shown(&self) -> &DocView {
        self.preview.as_ref().map_or(&self.view, |p| &p.view)
    }

    pub fn title(&self) -> String {
        let name = &self.structure().metadata.name;
        if name.is_empty() {
            self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            name.clone()
        }
    }

    pub fn file_name(&self) -> String {
        self.path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// Record the current content under `label` and switch to `view`.
    pub fn commit(&mut self, label: impl Into<String>, view: DocView) {
        self.undo.push_back(Snapshot { label: label.into(), structure: self.view.structure.clone() });
        let mut bytes: usize = self.undo.iter().map(|s| approx_bytes(&s.structure)).sum();
        while self.undo.len() > 1 && (self.undo.len() > MAX_HISTORY || bytes > MAX_HISTORY_BYTES) {
            if let Some(old) = self.undo.pop_front() {
                bytes -= approx_bytes(&old.structure);
            }
        }
        self.redo.clear();
        self.set_view(view);
    }

    fn set_view(&mut self, view: DocView) {
        self.view = view;
        self.preview = None;
        self.revision += 1;
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.back().map(|s| s.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }

    /// History labels, oldest first.
    pub fn history(&self) -> impl Iterator<Item = &str> {
        self.undo.iter().map(|s| s.label.as_str())
    }

    /// Undone steps that can be redone, next one first.
    pub fn redo_history(&self) -> impl Iterator<Item = &str> {
        self.redo.iter().rev().map(|s| s.label.as_str())
    }

    /// Content `steps` back (negative) or forward (positive) in the history,
    /// if that far exists (the caller builds its view, then `finish_jump`).
    pub fn jump_target(&self, steps: isize) -> Option<Arc<Structure>> {
        let n = steps.unsigned_abs();
        match steps.signum() {
            -1 if n <= self.undo.len() => Some(self.undo[self.undo.len() - n].structure.clone()),
            1 if n <= self.redo.len() => Some(self.redo[self.redo.len() - n].structure.clone()),
            _ => None,
        }
    }

    /// Move `steps` through the history (undo when negative) and show `view`,
    /// built from `jump_target(steps)`.
    pub fn finish_jump(&mut self, steps: isize, view: DocView) {
        let mut current = self.view.structure.clone();
        for _ in 0..steps.unsigned_abs() {
            let moved = if steps < 0 {
                self.undo.pop_back().map(|s| {
                    self.redo.push(Snapshot { label: s.label, structure: current.clone() });
                    s.structure
                })
            } else {
                self.redo.pop().map(|s| {
                    self.undo.push_back(Snapshot { label: s.label, structure: current.clone() });
                    s.structure
                })
            };
            match moved {
                Some(s) => current = s,
                None => return,
            }
        }
        self.set_view(view);
    }
}

/// `path` with the `.litematic` extension when it has none.
pub fn with_litematic_extension(path: PathBuf) -> PathBuf {
    if path.extension().is_none() { path.with_extension("litematic") } else { path }
}

/// Write `structure` as a .litematic laid out like its source regions
/// (named `names`), stamping the modification time when `touch` is set.
/// Returns the path actually written.
pub fn write_litematic(structure: &Structure, names: &[String], path: PathBuf, touch: bool) -> Result<PathBuf, String> {
    let path = with_litematic_extension(path);
    let regions = structure.source_output_regions(names);
    let mut meta = structure.metadata.clone();
    if touch {
        meta.time_modified =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    }
    let lit = structure.to_litematic(&regions, meta).map_err(|e| e.to_string())?;
    lit.write(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Minecraft version for a data version (nearest known release at or below it).
pub fn minecraft_version(data_version: i32) -> Option<&'static str> {
    const VERSIONS: &[(i32, &str)] = &[
        (2230, "1.15.2"),
        (2586, "1.16.5"),
        (2724, "1.17"),
        (2730, "1.17.1"),
        (2860, "1.18"),
        (2865, "1.18.1"),
        (2975, "1.18.2"),
        (3105, "1.19"),
        (3117, "1.19.1"),
        (3120, "1.19.2"),
        (3218, "1.19.3"),
        (3337, "1.19.4"),
        (3463, "1.20"),
        (3465, "1.20.1"),
        (3578, "1.20.2"),
        (3698, "1.20.3"),
        (3700, "1.20.4"),
        (3837, "1.20.5"),
        (3839, "1.20.6"),
        (3953, "1.21"),
        (3955, "1.21.1"),
        (4080, "1.21.2"),
        (4082, "1.21.3"),
        (4189, "1.21.4"),
        (4325, "1.21.5"),
        (4435, "1.21.6"),
        (4438, "1.21.7"),
        (4440, "1.21.8"),
        (4554, "1.21.9"),
        (4556, "1.21.10"),
        (4671, "1.21.11"),
    ];
    VERSIONS.iter().rev().find(|(dv, _)| *dv <= data_version).map(|(_, v)| *v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use litestudio_schematic::{BlockBox, BlockState, IVec3};

    /// A document over `n` stone blocks, without a file.
    fn doc(n: i32) -> Document {
        let s = Arc::new(structure(n));
        Document {
            id: 0,
            path: PathBuf::from("test.litematic"),
            regions: Vec::new(),
            view: DocView::build(s.clone(), None, 0).unwrap(),
            preview: None,
            load_time: Duration::ZERO,
            revision: 0,
            opened_blocks: s.block_count(),
            saved: s,
            undo: VecDeque::new(),
            redo: Vec::new(),
        }
    }

    fn structure(n: i32) -> Structure {
        Structure {
            palette: vec![BlockState::air(), BlockState::simple("minecraft:stone")],
            positions: (0..n).map(|x| IVec3::new(x, 0, 0)).collect(),
            states: vec![1; n as usize],
            source_boxes: vec![BlockBox::new(IVec3::ZERO, IVec3::new(n.max(1), 1, 1))],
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

    fn edit(d: &mut Document, n: i32) {
        d.commit(format!("{n}"), DocView::build(Arc::new(structure(n)), None, 0).unwrap());
    }

    fn jump(d: &mut Document, steps: isize) {
        let target = d.jump_target(steps).expect("in range");
        d.finish_jump(steps, DocView::build(target, None, 0).unwrap());
    }

    #[test]
    fn history_jumps_several_steps_and_back() {
        let mut d = doc(10);
        edit(&mut d, 8);
        edit(&mut d, 5);
        edit(&mut d, 3);
        assert!(d.is_dirty());
        jump(&mut d, -3);
        assert_eq!(d.structure().block_count(), 10, "back to the opened file");
        assert!(!d.is_dirty(), "undoing back to the file makes it clean");
        assert_eq!(d.redo_history().collect::<Vec<_>>(), ["8", "5", "3"]);
        jump(&mut d, 2);
        assert_eq!(d.structure().block_count(), 5);
        assert_eq!(d.history().collect::<Vec<_>>(), ["8", "5"]);
        assert!(d.jump_target(2).is_none(), "only one step left to redo");
        assert_eq!(d.opened_blocks, 10);
    }

    #[test]
    fn data_versions() {
        assert_eq!(minecraft_version(3218), Some("1.19.3"));
        assert_eq!(minecraft_version(3219), Some("1.19.3"));
        assert_eq!(minecraft_version(100), None);
        assert_eq!(minecraft_version(3463), Some("1.20"));
        assert_eq!(minecraft_version(3837), Some("1.20.5"));
        assert_eq!(minecraft_version(4080), Some("1.21.2"));
    }
}
