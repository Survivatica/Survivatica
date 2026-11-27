//! GPU-side copy of the meshed world: one record per chunk, mesh data in
//! paged pools, chunk origins in a storage buffer indexed by "slot".

use bytemuck::Zeroable;
use glam::{IVec3, Vec3};
use litestudio_mesh::{CHUNK, ChunkMesh, FACE_GROUPS, GridQuad, ModelVertex};
use rustc_hash::FxHashMap;

use crate::pool::{Allocation, BufferPool};

#[derive(Debug, Clone, Copy, bytemuck::Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Origin {
    pub xyz: [f32; 4],
}

pub(crate) struct GpuChunk {
    pub slot: u32,
    /// Opaque cube faces (one element per quad) and their direction groups.
    pub grid: Option<Allocation>,
    pub grid_groups: [u32; FACE_GROUPS + 1],
    pub grid_translucent: Option<Allocation>,
    /// Opaque model vertices (4 per quad) and their groups (in quads).
    pub model: Option<Allocation>,
    pub model_groups: [u32; FACE_GROUPS + 1],
    pub model_translucent: Option<Allocation>,
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SceneStats {
    pub chunks: usize,
    pub quads: u64,
    pub gpu_bytes_reserved: u64,
    pub gpu_bytes_used: u64,
}

pub struct Scene {
    pub(crate) chunks: FxHashMap<IVec3, GpuChunk>,
    /// Packed cube faces, read as a storage buffer by the grid shader.
    pub(crate) grid: BufferPool,
    /// Model vertices, bound as a vertex buffer.
    pub(crate) model: BufferPool,
    pub(crate) origins: Vec<Origin>,
    free_slots: Vec<u32>,
    pub(crate) origins_dirty: bool,
    /// Largest quad count of a single allocation (sizes the shared index buffer).
    pub(crate) max_quads: u32,
    quads: u64,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            chunks: FxHashMap::default(),
            grid: BufferPool::new(
                "litestudio grid quads",
                std::mem::size_of::<GridQuad>() as u64,
                wgpu::BufferUsages::STORAGE,
            ),
            model: BufferPool::new(
                "litestudio model vertices",
                std::mem::size_of::<ModelVertex>() as u64,
                wgpu::BufferUsages::VERTEX,
            ),
            origins: Vec::new(),
            free_slots: Vec::new(),
            origins_dirty: false,
            max_quads: 0,
            quads: 0,
        }
    }
}

impl Scene {
    /// Upload (or replace) a chunk mesh. Empty meshes just remove the chunk.
    pub fn insert(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, mesh: &ChunkMesh) {
        self.remove(mesh.coord);
        if mesh.is_empty() {
            return;
        }
        let slot = self.free_slots.pop().unwrap_or_else(|| {
            self.origins.push(Origin::zeroed());
            (self.origins.len() - 1) as u32
        });
        let origin = (mesh.coord * CHUNK).as_vec3();
        self.origins[slot as usize] = Origin { xyz: origin.extend(0.0).to_array() };
        self.origins_dirty = true;

        let mut upload_grid =
            |data: &[GridQuad]| (!data.is_empty()).then(|| self.grid.upload(device, queue, bytemuck::cast_slice(data)));
        let grid = upload_grid(&mesh.grid);
        let grid_translucent = upload_grid(&mesh.grid_translucent);
        let mut upload_model = |data: &[ModelVertex]| {
            (!data.is_empty()).then(|| self.model.upload(device, queue, bytemuck::cast_slice(data)))
        };
        let model = upload_model(&mesh.model);
        let model_translucent = upload_model(&mesh.model_translucent);

        for q in [
            grid.map(|a| a.len),
            grid_translucent.map(|a| a.len),
            model.map(|a| a.len / 4),
            model_translucent.map(|a| a.len / 4),
        ]
        .into_iter()
        .flatten()
        {
            self.max_quads = self.max_quads.max(q);
        }
        self.quads += mesh.quad_count() as u64;
        self.chunks.insert(
            mesh.coord,
            GpuChunk {
                slot,
                grid,
                grid_groups: mesh.grid_groups,
                grid_translucent,
                model,
                model_groups: mesh.model_groups,
                model_translucent,
                min: origin,
                max: origin + Vec3::splat(CHUNK as f32),
            },
        );
    }

    pub fn remove(&mut self, coord: IVec3) {
        let Some(c) = self.chunks.remove(&coord) else { return };
        for a in [c.grid, c.grid_translucent].into_iter().flatten() {
            self.quads -= u64::from(a.len);
            self.grid.free(a);
        }
        for a in [c.model, c.model_translucent].into_iter().flatten() {
            self.quads -= u64::from(a.len / 4);
            self.model.free(a);
        }
        self.free_slots.push(c.slot);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn contains(&self, coord: IVec3) -> bool {
        self.chunks.contains_key(&coord)
    }

    pub fn stats(&self) -> SceneStats {
        let (gt, gu) = self.grid.memory();
        let (mt, mu) = self.model.memory();
        SceneStats {
            chunks: self.chunks.len(),
            quads: self.quads,
            gpu_bytes_reserved: gt + mt,
            gpu_bytes_used: gu + mu,
        }
    }
}
