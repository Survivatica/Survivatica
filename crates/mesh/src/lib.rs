//! Turning a [`Structure`](litestudio_schematic::Structure) into GPU-ready meshes.
//!
//! * [`VoxelWorld`]: dense 32³ chunks of palette indices.
//! * [`model`]: baked block geometry and textures (the input contract), and
//!   [`RenderPalette`] built from it (or from flat colours, [`appearance`]).
//! * [`Mesher`]: per-chunk meshing with hidden-face removal, greedy merging of
//!   cube faces, per-vertex ambient occlusion and model geometry.
//! * [`mesh_chunks`]: parallel meshing that streams results to a callback, so a
//!   UI can upload chunks while the rest is still being built.

pub mod appearance;
mod mesher;
pub mod model;
mod palette;
mod vertex;
mod world;

use glam::IVec3;
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub use mesher::{ChunkMesh, FACE_GROUPS, Mesher};
pub use palette::RenderPalette;
pub use vertex::{GridQuad, MAX_TEXTURES, MAX_TINTS, ModelVertex, shade_for_dir, shade_for_normal};
pub use world::{CHUNK, ChunkFilter, RayHit, VisibilityFilter, Voxel, VoxelWorld};

/// Mesh `coords` in parallel, calling `sink` for every chunk as soon as it is
/// ready (from worker threads). Stops early when `cancel` is set.
pub fn mesh_chunks(
    world: &VoxelWorld,
    palette: &RenderPalette,
    filter: &VisibilityFilter,
    coords: &[IVec3],
    cancel: &AtomicBool,
    sink: &(dyn Fn(ChunkMesh) + Sync),
) {
    coords.par_iter().for_each_init(Mesher::default, |mesher, &c| {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        sink(mesher.mesh(world, palette, filter, c));
    });
}

/// Chunk coordinates sorted from the centre outwards, so the middle of a build
/// appears first while streaming.
pub fn coords_center_out(world: &VoxelWorld) -> Vec<IVec3> {
    let mut v: Vec<IVec3> = world.chunk_coords().collect();
    if let Some(b) = world.bounds() {
        let c = (b.min + b.max) / 2 / CHUNK;
        v.sort_by_key(|p| (*p - c).length_squared());
    }
    v
}
