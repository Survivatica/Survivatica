//! An opened schematic: its current content, the derived 3D view, and the
//! edit history — every step as a compact diff (what gets saved with the
//! work), the last ones also as whole structures for instant undo.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use litestudio_assets::ResourcePacks;
use litestudio_mesh::{RenderPalette, VoxelWorld};
use litestudio_schematic::{BlockBox, Litematic, Structure, StructureDiff};
use litestudio_store::{StepInfo, StepSummary, WorkInfo};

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

/// One edit, as saved with the work.
#[derive(Clone)]
pub struct Step {
    /// `seq` is its position in the history once saved.
    pub info: StepInfo,
    pub diff: Arc<StructureDiff>,
}

impl Step {
    /// The edit turning `old` into `new` (in the background: it compares every block).
    pub fn compute(label: String, kind: &str, old: &Structure, new: &Structure) -> Self {
        let diff = StructureDiff::between(old, new);
        let s = diff.summary(old);
        let summary = StepSummary {
            removed: s.removed,
            added: s.added,
            changed: s.changed.into_iter().map(|((a, b), n)| (a, b, n)).collect(),
        };
        Self {
            info: StepInfo {
                seq: 0,
                label,
                kind: kind.to_owned(),
                created_at: litestudio_store::now_ms(),
                blocks_before: old.block_count() as u64,
                blocks_after: new.block_count() as u64,
                summary,
            },
            diff: Arc::new(diff),
        }
    }
}

/// The saved work this document is.
#[derive(Debug, Clone)]
pub struct WorkLink {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    /// Last saved (ms since the epoch).
    pub saved_at: i64,
    /// Leading steps already on disk as they are in memory.
    pub persisted: usize,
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
    /// Content as opened, before any step.
    pub base: Arc<Structure>,
    /// The whole history (done, then undone); `head` steps are applied.
    steps: Vec<Step>,
    head: usize,
    pub work: Option<WorkLink>,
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
            saved: structure.clone(),
            base: structure,
            path: path.to_owned(),
            regions,
            view,
            preview: None,
            load_time: t.elapsed(),
            revision: 0,
            steps: Vec::new(),
            head: 0,
            work: None,
            undo: VecDeque::new(),
            redo: Vec::new(),
        })
    }

    /// Open a saved work: its base file, then every step replayed. Undo and
    /// redo work as before saving.
    pub fn load_work(
        work: &WorkInfo,
        infos: Vec<StepInfo>,
        base_path: &Path,
        step_paths: &[PathBuf],
        packs: Option<&ResourcePacks>,
        resources: u64,
        job: &JobHandle,
    ) -> Result<Self, String> {
        let t = Instant::now();
        let lit = Litematic::read(base_path).map_err(|e| format!("couldn't read the saved work: {e}"))?;
        let regions = lit
            .regions
            .iter()
            .map(|r| SourceRegion { name: r.name.clone(), bounds: r.bounds(), blocks: r.non_air_count() })
            .collect();
        let base = Arc::new(Structure::from_litematic(&lit).map_err(|e| e.to_string())?);
        drop(lit);
        let n = infos.len().min(step_paths.len());
        let head = (work.head as usize).min(n);
        let mut steps = Vec::with_capacity(n);
        let mut undo = VecDeque::new();
        let mut redo_forward = Vec::new();
        let mut current = base.clone();
        let mut cur = base.clone();
        for (k, (info, path)) in infos.into_iter().zip(step_paths).enumerate() {
            if job.is_cancelled() {
                return Err("loading cancelled".into());
            }
            job.set_progress(0.1 + 0.7 * k as f32 / n.max(1) as f32);
            let (_, nbt) = litestudio_schematic::nbt::read_file(path)
                .map_err(|e| format!("history step {} is unreadable: {e}", k + 1))?;
            let diff = StructureDiff::from_nbt(&nbt).map_err(|e| format!("history step {}: {e}", k + 1))?;
            let next = Arc::new(diff.apply(&cur).map_err(|e| format!("history step {}: {e}", k + 1))?);
            if k < head {
                push_bounded(&mut undo, Snapshot { label: info.label.clone(), structure: cur.clone() });
                if k + 1 == head {
                    current = next.clone();
                }
            } else {
                redo_forward.push(Snapshot { label: info.label.clone(), structure: next.clone() });
            }
            steps.push(Step { info, diff: Arc::new(diff) });
            cur = next;
        }
        redo_forward.reverse();
        let view = DocView::build(current.clone(), packs, resources)?;
        job.set_progress(1.0);
        Ok(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            opened_blocks: base.block_count(),
            saved: current,
            base,
            path: work.source_path.clone(),
            regions,
            view,
            preview: None,
            load_time: t.elapsed(),
            revision: 0,
            head,
            work: Some(WorkLink {
                id: work.id.clone(),
                name: work.name.clone(),
                created_at: work.created_at,
                saved_at: work.saved_at,
                persisted: steps.len(),
            }),
            steps,
            undo,
            redo: redo_forward,
        })
    }

    /// Every step (done, then undone) and how many are done.
    pub fn steps(&self) -> (&[Step], usize) {
        (&self.steps, self.head)
    }

    /// The work was saved with `structure` shown (it may have changed since).
    pub fn mark_work_saved(&mut self, link: WorkLink, structure: Arc<Structure>) {
        self.work = Some(link);
        self.saved = structure;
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

    /// Apply `step` (computed from the current content) and switch to `view`.
    pub fn commit(&mut self, step: Step, view: DocView) {
        push_bounded(
            &mut self.undo,
            Snapshot { label: step.info.label.clone(), structure: self.view.structure.clone() },
        );
        self.redo.clear();
        self.steps.truncate(self.head);
        if let Some(w) = &mut self.work {
            w.persisted = w.persisted.min(self.head);
        }
        self.steps.push(step);
        self.head += 1;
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
            self.head = if steps < 0 { self.head.saturating_sub(1) } else { (self.head + 1).min(self.steps.len()) };
        }
        self.set_view(view);
    }
}

/// Files to write to save a work: taken on the UI thread, written in the
/// background, then the database rows are recorded.
pub struct WorkFiles {
    /// The schematic as opened (only the first time).
    pub base: Option<(Arc<Structure>, Vec<String>, PathBuf)>,
    /// Steps not on disk yet: (file, diff).
    pub steps: Vec<(PathBuf, Arc<StructureDiff>)>,
    pub steps_dir: PathBuf,
    /// Step files beyond this count are left from an older history: removed.
    pub keep: usize,
}

impl WorkFiles {
    pub fn write(&self) -> Result<(), String> {
        let err = |what: &str, e: &dyn std::fmt::Display| format!("couldn't save the work ({what}): {e}");
        std::fs::create_dir_all(&self.steps_dir).map_err(|e| err("folder", &e))?;
        if let Some((structure, names, path)) = &self.base {
            write_litematic(structure, names, path.clone(), false).map_err(|e| err("schematic", &e))?;
        }
        for (path, diff) in &self.steps {
            // Written aside then renamed: a step file is whole or absent.
            let tmp = path.with_extension("tmp");
            litestudio_schematic::nbt::write_file(&tmp, &diff.to_nbt(), litestudio_schematic::nbt::Compression::Gzip)
                .map_err(|e| err("history", &e))?;
            std::fs::rename(&tmp, path).map_err(|e| err("history", &e))?;
        }
        for entry in std::fs::read_dir(&self.steps_dir).map_err(|e| err("folder", &e))?.flatten() {
            let name = entry.file_name();
            let seq = name.to_string_lossy().strip_suffix(".nbt").and_then(|n| n.parse::<usize>().ok());
            if seq.is_some_and(|s| s > self.keep) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        Ok(())
    }
}

impl Document {
    /// What to write to save this document as work `id` in `store`'s folder.
    pub fn work_files(&self, store: &litestudio_store::Store, id: &str) -> WorkFiles {
        let persisted = self.work.as_ref().filter(|w| w.id == id).map_or(0, |w| w.persisted);
        let base = self.work.is_none().then(|| {
            let names = self.regions.iter().map(|r| r.name.clone()).collect();
            (self.base.clone(), names, store.base_path(id))
        });
        WorkFiles {
            base,
            steps: (persisted..self.steps.len())
                .map(|i| (store.step_path(id, i as u32 + 1), self.steps[i].diff.clone()))
                .collect(),
            steps_dir: store.work_dir(id).join("steps"),
            keep: self.steps.len(),
        }
    }

    /// The database rows of this document saved as `link`.
    pub fn work_rows(&self, link: &WorkLink, items: &ItemTotals) -> (WorkInfo, Vec<StepInfo>) {
        let work = WorkInfo {
            id: link.id.clone(),
            name: link.name.clone(),
            source_path: self.path.clone(),
            created_at: link.created_at,
            saved_at: litestudio_store::now_ms(),
            head: self.head as u32,
            base_blocks: self.base.block_count() as u64,
            blocks: self.structure().block_count() as u64,
            base_items: items.base,
            items: items.current,
            dropped_items: items.dropped.clone(),
        };
        let steps =
            self.steps.iter().enumerate().map(|(i, s)| StepInfo { seq: i as u32 + 1, ..s.info.clone() }).collect();
        (work, steps)
    }
}

/// Items a player needs, as opened and now, and the item types no longer
/// needed at all (what the edits saved from farming).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemTotals {
    pub base: u64,
    pub current: u64,
    pub dropped: Vec<String>,
}

/// Item id → quantity needed to build `s` (same rules as the bill of materials).
fn items_needed(s: &Structure) -> std::collections::BTreeMap<String, u64> {
    use litestudio_materials::{BlockItemResolver, FluidPolicy, MaterialTable};
    let table = MaterialTable::build(&s.palette, &BlockItemResolver::new(FluidPolicy::Ignore));
    let hist = table.histogram(s.states.iter().copied());
    table.item_ids.iter().cloned().zip(hist).filter(|(_, q)| *q > 0).collect()
}

pub fn item_totals(base: &Structure, current: &Structure) -> ItemTotals {
    let (before, after) = (items_needed(base), items_needed(current));
    ItemTotals {
        base: before.values().sum(),
        current: after.values().sum(),
        dropped: before.keys().filter(|id| !after.contains_key(*id)).cloned().collect(),
    }
}

/// Add an undo snapshot, dropping the oldest ones beyond the limits.
fn push_bounded(undo: &mut VecDeque<Snapshot>, snapshot: Snapshot) {
    undo.push_back(snapshot);
    let mut bytes: usize = undo.iter().map(|s| approx_bytes(&s.structure)).sum();
    while undo.len() > 1 && (undo.len() > MAX_HISTORY || bytes > MAX_HISTORY_BYTES) {
        if let Some(old) = undo.pop_front() {
            bytes -= approx_bytes(&old.structure);
        }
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
    write_litematic_stamped(structure, names, path, touch, None)
}

/// Like [`write_litematic`], recording a project id in the metadata (to
/// recognise the file when it is placed in a world).
pub fn write_litematic_stamped(
    structure: &Structure,
    names: &[String],
    path: PathBuf,
    touch: bool,
    project: Option<&str>,
) -> Result<PathBuf, String> {
    let path = with_litematic_extension(path);
    let regions = structure.source_output_regions(names);
    let mut meta = structure.metadata.clone();
    if let Some(id) = project {
        meta.extra.insert(crate::projects::METADATA_KEY.into(), litestudio_schematic::nbt::Tag::String(id.into()));
    }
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
            saved: s.clone(),
            base: s,
            steps: Vec::new(),
            head: 0,
            work: None,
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
        let new = Arc::new(structure(n));
        let step = Step::compute(format!("{n}"), "test", d.structure(), &new);
        d.commit(step, DocView::build(new, None, 0).unwrap());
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
    fn items_saved_by_the_edits() {
        let mut base = structure(4);
        base.palette.push(litestudio_schematic::BlockState::simple("minecraft:gold_block"));
        base.states[3] = 2;
        let mut now = base.clone();
        now.positions.truncate(2);
        now.states.truncate(2);
        let t = item_totals(&base, &now);
        assert_eq!((t.base, t.current), (4, 2));
        assert_eq!(t.dropped, ["minecraft:gold_block"]);
    }

    #[test]
    fn history_follows_undo_redo_and_new_edits() {
        let mut d = doc(10);
        edit(&mut d, 8);
        edit(&mut d, 5);
        assert_eq!(d.steps().0.len(), 2);
        jump(&mut d, -1);
        assert_eq!(d.steps().1, 1);
        assert_eq!(d.steps().0.len(), 2, "undone steps stay until a new edit");
        edit(&mut d, 2);
        let (steps, head) = d.steps();
        assert_eq!((steps.len(), head), (2, 2));
        assert_eq!(steps[1].info.label, "2");
        assert_eq!(steps[1].info.summary.removed.get("minecraft:stone"), Some(&6));
    }

    #[test]
    fn saved_work_reopens_with_its_history() {
        let dir = std::env::temp_dir().join(format!("survivatica-doc-{}", litestudio_store::new_id()));
        let store = litestudio_store::Store::open(&dir).unwrap();
        let mut d = doc(10);
        edit(&mut d, 8);
        edit(&mut d, 5);
        edit(&mut d, 3);
        jump(&mut d, -1);
        let link = WorkLink { id: "w".into(), name: "test".into(), created_at: 0, saved_at: 0, persisted: 0 };
        d.work_files(&store, "w").write().unwrap();
        let (work, infos) = d.work_rows(&link, &item_totals(&d.base, d.structure()));
        assert_eq!(work.head, 2);
        let paths: Vec<PathBuf> = infos.iter().map(|s| store.step_path("w", s.seq)).collect();
        let ctx = eframe::egui::Context::default();
        let base = store.base_path("w");
        let mut job = crate::jobs::Job::spawn("load", &ctx, move |job| {
            Document::load_work(&work, infos, &base, &paths, None, 0, job)
        });
        let loaded = loop {
            if let Some(r) = job.poll() {
                break r.unwrap();
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(loaded.structure().block_count(), 5);
        assert!(!loaded.is_dirty());
        assert_eq!(loaded.history().collect::<Vec<_>>(), ["8", "5"]);
        assert_eq!(loaded.redo_history().collect::<Vec<_>>(), ["3"]);
        assert_eq!(loaded.steps().0.len(), 3);
        let mut loaded = loaded;
        jump(&mut loaded, 1);
        assert_eq!(loaded.structure().block_count(), 3);
        jump(&mut loaded, -3);
        assert_eq!(loaded.structure().block_count(), 10);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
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
