//! Chunked dense voxel storage built from a sparse [`Structure`].

use std::sync::Arc;

use glam::IVec3;
use litestudio_schematic::{BlockBox, Structure};
use rustc_hash::FxHashMap;

/// Chunk edge length in blocks.
pub const CHUNK: i32 = 32;
pub const CHUNK_VOLUME: usize = (CHUNK * CHUNK * CHUNK) as usize;

/// Palette index per voxel (0 = air). Palettes larger than `u16::MAX` are not
/// supported by the viewer.
pub type Voxel = u16;

pub struct Chunk {
    pub voxels: Box<[Voxel; CHUNK_VOLUME]>,
    pub count: u32,
}

impl Chunk {
    fn empty() -> Self {
        Self { voxels: vec![0; CHUNK_VOLUME].into_boxed_slice().try_into().expect("size"), count: 0 }
    }

    #[inline]
    pub fn index(local: IVec3) -> usize {
        ((local.y * CHUNK + local.z) * CHUNK + local.x) as usize
    }
}

/// What part of the world to show.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VisibilityFilter {
    /// Hide blocks above this Y (layer view).
    pub y_max: Option<i32>,
    /// Only show blocks inside one of these boxes (selected regions).
    pub regions: Option<Arc<[BlockBox]>>,
    /// Only show these palette entries (`mask[state]`), e.g. to locate one block type.
    pub states: Option<Arc<[bool]>>,
}

impl VisibilityFilter {
    pub fn is_unfiltered(&self) -> bool {
        self.y_max.is_none() && self.regions.is_none() && self.states.is_none()
    }

    /// Whether blocks of this palette entry may be shown.
    #[inline]
    pub fn accepts_state(&self, state: Voxel) -> bool {
        self.states.as_ref().is_none_or(|m| m.get(usize::from(state)).copied().unwrap_or(false))
    }

    #[inline]
    pub fn accepts(&self, p: IVec3) -> bool {
        self.y_max.is_none_or(|y| p.y <= y) && self.regions.as_ref().is_none_or(|r| r.iter().any(|b| b.contains(p)))
    }

    /// The same filter restricted to what can matter inside `area` (fewer boxes to test).
    pub fn restricted_to(&self, area: &BlockBox) -> ChunkFilter {
        let boxes = self.regions.as_ref().map(|r| r.iter().filter_map(|b| b.intersection(area)).collect::<Vec<_>>());
        let covers_all = boxes.as_ref().is_some_and(|b| b.iter().any(|b| b.intersection(area) == Some(*area)));
        ChunkFilter { y_max: self.y_max, boxes: if covers_all { None } else { boxes } }
    }

    /// Chunks whose mesh may change when switching from `self` to `other`.
    pub fn affected_chunks(&self, other: &Self, world: &VoxelWorld) -> Vec<IVec3> {
        if self.regions != other.regions || self.states != other.states {
            return world.chunk_coords().collect();
        }
        match (self.y_max, other.y_max) {
            (a, b) if a == b => Vec::new(),
            (Some(a), Some(b)) => {
                // Only chunk layers between the two cuts (plus the one below each
                // cut, whose top faces may become visible) change.
                let (lo, hi) = (a.min(b), a.max(b));
                let (c0, c1) = (lo.div_euclid(CHUNK) - 1, (hi + 1).div_euclid(CHUNK));
                world.chunk_coords().filter(|c| (c0..=c1).contains(&c.y)).collect()
            }
            _ => world.chunk_coords().collect(),
        }
    }
}

/// A [`VisibilityFilter`] pre-restricted to one chunk.
#[derive(Debug, Clone, PartialEq)]
pub struct ChunkFilter {
    y_max: Option<i32>,
    /// `None` = no box restriction in this area.
    boxes: Option<Vec<BlockBox>>,
}

impl ChunkFilter {
    pub fn is_unfiltered(&self) -> bool {
        self.y_max.is_none() && self.boxes.is_none()
    }

    #[inline]
    pub fn accepts(&self, p: IVec3) -> bool {
        self.y_max.is_none_or(|y| p.y <= y) && self.boxes.as_ref().is_none_or(|b| b.iter().any(|b| b.contains(p)))
    }
}

pub struct VoxelWorld {
    chunks: FxHashMap<IVec3, Chunk>,
    bounds: Option<BlockBox>,
}

impl VoxelWorld {
    pub fn from_structure(s: &Structure) -> Self {
        assert!(s.palette.len() <= usize::from(Voxel::MAX), "palette too large for the viewer");
        let mut chunks: FxHashMap<IVec3, Chunk> = FxHashMap::default();
        for (&p, &state) in s.positions.iter().zip(&s.states) {
            let c = p.div_euclid(IVec3::splat(CHUNK));
            let local = p.rem_euclid(IVec3::splat(CHUNK));
            let chunk = chunks.entry(c).or_insert_with(Chunk::empty);
            let slot = &mut chunk.voxels[Chunk::index(local)];
            if *slot == 0 {
                chunk.count += 1;
            }
            *slot = state as Voxel;
        }
        Self { chunks, bounds: s.content_bounds() }
    }

    pub fn bounds(&self) -> Option<BlockBox> {
        self.bounds
    }

    pub fn chunk(&self, coord: IVec3) -> Option<&Chunk> {
        self.chunks.get(&coord)
    }

    pub fn chunk_coords(&self) -> impl Iterator<Item = IVec3> + '_ {
        self.chunks.keys().copied()
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// Voxel at an absolute position (0 when empty or outside).
    #[inline]
    pub fn get(&self, p: IVec3) -> Voxel {
        let c = p.div_euclid(IVec3::splat(CHUNK));
        self.chunks.get(&c).map_or(0, |ch| ch.voxels[Chunk::index(p.rem_euclid(IVec3::splat(CHUNK)))])
    }
}

/// Result of [`VoxelWorld::raycast`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RayHit {
    pub pos: IVec3,
    pub state: Voxel,
    /// Normal of the face that was entered (zero if the ray starts inside).
    pub normal: IVec3,
}

impl VoxelWorld {
    /// First visible voxel along a ray (Amanatides & Woo DDA), up to `max_dist` blocks.
    pub fn raycast(
        &self,
        origin: glam::Vec3,
        dir: glam::Vec3,
        max_dist: f32,
        filter: &VisibilityFilter,
        visible: impl Fn(Voxel) -> bool,
    ) -> Option<RayHit> {
        let dir = dir.try_normalize()?;
        let mut cell = origin.floor().as_ivec3();
        let step = dir.signum().as_ivec3();
        let inv = dir.recip().abs();
        // Ray parameter of the first boundary crossed on one axis; never for
        // an axis the ray does not move along (0 × ∞ would be NaN when the
        // origin lies exactly on a boundary, and NaN never wins a comparison).
        let first_crossing = |o: f32, d: f32, c: i32, inv: f32| {
            if d == 0.0 {
                f32::INFINITY
            } else if d > 0.0 {
                (c as f32 + 1.0 - o) * inv
            } else {
                (o - c as f32) * inv
            }
        };
        let mut t_max = glam::Vec3::new(
            first_crossing(origin.x, dir.x, cell.x, inv.x),
            first_crossing(origin.y, dir.y, cell.y, inv.y),
            first_crossing(origin.z, dir.z, cell.z, inv.z),
        );
        let mut normal = IVec3::ZERO;
        let mut t = 0.0;
        while t <= max_dist {
            let v = self.get(cell);
            if v != 0 && visible(v) && filter.accepts_state(v) && filter.accepts(cell) {
                return Some(RayHit { pos: cell, state: v, normal });
            }
            let axis = if t_max.x < t_max.y && t_max.x < t_max.z {
                0
            } else if t_max.y < t_max.z {
                1
            } else {
                2
            };
            t = t_max[axis];
            t_max[axis] += inv[axis];
            cell[axis] += step[axis];
            normal = IVec3::ZERO;
            normal[axis] = -step[axis];
        }
        None
    }
}
