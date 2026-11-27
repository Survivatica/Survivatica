//! Background meshing streamed to the GPU.
//!
//! Chunks are meshed on the rayon pool and sent back through a channel; the UI
//! thread uploads a bounded amount per frame so the window stays responsive
//! while a huge schematic is still streaming in. When the visibility filter
//! changes, only the affected chunks are re-meshed, and results from an older
//! request are dropped.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui;
use glam::IVec3;
use litestudio_mesh::{ChunkMesh, RenderPalette, VisibilityFilter, VoxelWorld, mesh_chunks};
use rustc_hash::FxHashSet;

type Message = (u64, ChunkMesh);

pub struct MeshStreamer {
    tx: Sender<Message>,
    rx: Receiver<Message>,
    generation: u64,
    cancel: Arc<AtomicBool>,
    /// Chunks whose GPU mesh does not match the current filter yet.
    dirty: FxHashSet<IVec3>,
    total: usize,
}

impl Default for MeshStreamer {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self { tx, rx, generation: 0, cancel: Arc::default(), dirty: FxHashSet::default(), total: 0 }
    }
}

impl MeshStreamer {
    /// Mark `coords` as stale and (re)start meshing everything still stale.
    pub fn request(
        &mut self,
        ctx: &egui::Context,
        world: &Arc<VoxelWorld>,
        palette: &Arc<RenderPalette>,
        filter: VisibilityFilter,
        coords: impl IntoIterator<Item = IVec3>,
    ) {
        self.cancel.store(true, Ordering::Relaxed);
        self.dirty.extend(coords);
        if self.dirty.is_empty() {
            return;
        }
        self.generation += 1;
        self.cancel = Arc::default();
        self.total = self.dirty.len();

        // Centre of the build first, so something useful appears immediately.
        let mut coords: Vec<IVec3> = self.dirty.iter().copied().collect();
        if let Some(b) = world.bounds() {
            let c = (b.min + b.max) / 2 / litestudio_mesh::CHUNK;
            coords.sort_by_key(|p| (*p - c).length_squared());
        }
        let (world, palette, cancel, tx, ctx, generation) =
            (world.clone(), palette.clone(), self.cancel.clone(), self.tx.clone(), ctx.clone(), self.generation);
        std::thread::Builder::new()
            .name("litestudio-mesher".into())
            .spawn(move || {
                mesh_chunks(&world, &palette, &filter, &coords, &cancel, &|mesh| {
                    // Fails only when the streamer is gone.
                    let _ = tx.send((generation, mesh));
                    ctx.request_repaint();
                });
            })
            .expect("spawning the mesher thread");
    }

    /// Meshes ready for upload, at most about `budget_bytes` of vertex data.
    pub fn drain(&mut self, budget_bytes: usize) -> Vec<ChunkMesh> {
        let mut out = Vec::new();
        let mut bytes = 0;
        while bytes < budget_bytes {
            let Ok((generation, mesh)) = self.rx.try_recv() else { break };
            if generation != self.generation {
                continue;
            }
            self.dirty.remove(&mesh.coord);
            bytes += mesh.byte_size();
            out.push(mesh);
        }
        out
    }

    /// Fraction of the current request already uploaded (1 when idle).
    pub fn progress(&self) -> f32 {
        if self.total == 0 { 1.0 } else { 1.0 - self.dirty.len() as f32 / self.total as f32 }
    }

    pub fn is_busy(&self) -> bool {
        !self.dirty.is_empty()
    }

    pub fn reset(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.dirty.clear();
        self.total = 0;
        self.generation += 1;
    }
}

impl Drop for MeshStreamer {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
