//! Chunk meshing: hidden-face removal, greedy merging of cube faces, ambient
//! occlusion, and baking of arbitrary model geometry.
//!
//! Output per chunk:
//! * cube faces as [`GridQuad`]s, opaque ones grouped by direction so the
//!   renderer can skip groups facing away from the camera;
//! * other geometry as [`ModelVertex`] quads, grouped by direction when
//!   axis-aligned (last group = any orientation).

use glam::{IVec3, Vec3};

use crate::model::{CubeFace, Dir, RenderLayer};
use crate::palette::RenderPalette;
use crate::vertex::{GridQuad, ModelVertex, shade_for_normal};
use crate::world::{CHUNK, Chunk, VisibilityFilter, Voxel, VoxelWorld};

const P: i32 = CHUNK + 2; // padded edge
const P_VOL: usize = (P * P * P) as usize;

/// Direction groups (`Dir as usize`) plus one group for any orientation.
pub const FACE_GROUPS: usize = 7;

#[derive(Debug, Default, Clone)]
pub struct ChunkMesh {
    pub coord: IVec3,
    /// Opaque (solid + cutout) cube faces; group `g` is `grid_groups[g]..grid_groups[g+1]`.
    pub grid: Vec<GridQuad>,
    pub grid_groups: [u32; FACE_GROUPS + 1],
    pub grid_translucent: Vec<GridQuad>,
    /// Opaque model vertices (4 per quad); group bounds are in quads.
    pub model: Vec<ModelVertex>,
    pub model_groups: [u32; FACE_GROUPS + 1],
    pub model_translucent: Vec<ModelVertex>,
}

impl ChunkMesh {
    pub fn is_empty(&self) -> bool {
        self.grid.is_empty()
            && self.grid_translucent.is_empty()
            && self.model.is_empty()
            && self.model_translucent.is_empty()
    }

    pub fn quad_count(&self) -> usize {
        self.grid.len() + self.grid_translucent.len() + (self.model.len() + self.model_translucent.len()) / 4
    }

    /// GPU bytes needed by this mesh.
    pub fn byte_size(&self) -> usize {
        (self.grid.len() + self.grid_translucent.len()) * std::mem::size_of::<GridQuad>()
            + (self.model.len() + self.model_translucent.len()) * std::mem::size_of::<ModelVertex>()
    }

    /// World-space origin of the chunk (its min corner).
    pub fn origin(&self) -> IVec3 {
        self.coord * CHUNK
    }
}

#[derive(Default)]
struct Builder {
    grid: [Vec<GridQuad>; FACE_GROUPS],
    grid_translucent: Vec<GridQuad>,
    model: [Vec<ModelVertex>; FACE_GROUPS],
    model_translucent: Vec<ModelVertex>,
}

impl Builder {
    fn finish(self, out: &mut ChunkMesh) {
        fn flatten<T>(groups: [Vec<T>; FACE_GROUPS], per_quad: usize, bounds: &mut [u32; FACE_GROUPS + 1]) -> Vec<T> {
            let mut all = Vec::with_capacity(groups.iter().map(Vec::len).sum());
            for (g, v) in groups.into_iter().enumerate() {
                bounds[g] = (all.len() / per_quad) as u32;
                all.extend(v);
            }
            bounds[FACE_GROUPS] = (all.len() / per_quad) as u32;
            all
        }
        out.grid = flatten(self.grid, 1, &mut out.grid_groups);
        out.model = flatten(self.model, 4, &mut out.model_groups);
        out.grid_translucent = self.grid_translucent;
        out.model_translucent = self.model_translucent;
    }
}

/// Reusable per-thread scratch buffers.
pub struct Mesher {
    voxels: Vec<Voxel>,
    occ: Vec<bool>,
    mask: Vec<u64>,
}

impl Default for Mesher {
    fn default() -> Self {
        Self { voxels: vec![0; P_VOL], occ: vec![false; P_VOL], mask: vec![0; (CHUNK * CHUNK) as usize] }
    }
}

#[inline]
fn pidx(p: IVec3) -> usize {
    (((p.y + 1) * P + (p.z + 1)) * P + (p.x + 1)) as usize
}

const AXES: [IVec3; 3] = [IVec3::X, IVec3::Y, IVec3::Z];

/// Mask key for one cube face (never 0; 0 means "no face").
#[inline]
fn face_key(face: &CubeFace, translucent: bool, ao: u8) -> u64 {
    1 | u64::from(face.texture) << 1
        | u64::from(face.tint) << 12
        | u64::from(face.uv_rotation & 3) << 24
        | u64::from(face.shade) << 26
        | u64::from(translucent) << 27
        | u64::from(ao) << 28
}

fn decode_key(key: u64) -> (CubeFace, bool, [u8; 4]) {
    let face = CubeFace {
        texture: (key >> 1 & 0x7FF) as u16,
        tint: (key >> 12 & 0xFFF) as u16,
        uv_rotation: (key >> 24 & 3) as u8,
        shade: key >> 26 & 1 == 1,
    };
    let ao = (key >> 28 & 0xFF) as u8;
    (face, key >> 27 & 1 == 1, [ao & 3, ao >> 2 & 3, ao >> 4 & 3, ao >> 6 & 3])
}

impl Mesher {
    pub fn mesh(
        &mut self,
        world: &VoxelWorld,
        palette: &RenderPalette,
        filter: &VisibilityFilter,
        coord: IVec3,
    ) -> ChunkMesh {
        let mut out = ChunkMesh { coord, ..Default::default() };
        let Some(chunk) = world.chunk(coord) else { return out };
        if chunk.count == 0 {
            return out;
        }
        self.load(world, palette, filter, coord, chunk);
        let mut b = Builder::default();
        self.cubes(palette, &mut b);
        self.models(palette, &mut b);
        b.finish(&mut out);
        out
    }

    /// Copy the chunk and a one-voxel shell of its neighbours into the padded grid.
    fn load(
        &mut self,
        world: &VoxelWorld,
        palette: &RenderPalette,
        filter: &VisibilityFilter,
        coord: IVec3,
        chunk: &Chunk,
    ) {
        let origin = coord * CHUNK;
        let area = litestudio_schematic::BlockBox::new(origin - IVec3::ONE, origin + IVec3::splat(CHUNK + 1));
        let by_state = filter.states.is_some();
        let state_filter = filter;
        let filter = filter.restricted_to(&area);
        let filtered = !filter.is_unfiltered();
        for y in -1..=CHUNK {
            for z in -1..=CHUNK {
                for x in -1..=CHUNK {
                    let l = IVec3::new(x, y, z);
                    let inside = (0..CHUNK).contains(&x) && (0..CHUNK).contains(&y) && (0..CHUNK).contains(&z);
                    let mut v = if inside { chunk.voxels[Chunk::index(l)] } else { world.get(origin + l) };
                    if v != 0
                        && ((filtered && !filter.accepts(origin + l)) || (by_state && !state_filter.accepts_state(v)))
                    {
                        v = 0;
                    }
                    let i = pidx(l);
                    self.voxels[i] = v;
                    self.occ[i] = v != 0 && palette.baked.occludes(u32::from(v));
                }
            }
        }
    }

    #[inline]
    fn occ_at(&self, p: IVec3) -> bool {
        self.occ[pidx(p)]
    }

    /// Per-vertex AO (0 = darkest, 3 = none) for the 4 corners of a face,
    /// ordered (u-,v-), (u+,v-), (u+,v+), (u-,v+), packed 2 bits each.
    fn ao(&self, layer: IVec3, eu: IVec3, ev: IVec3) -> u8 {
        let corner = |su: i32, sv: i32| {
            let s1 = self.occ_at(layer + eu * su);
            let s2 = self.occ_at(layer + ev * sv);
            let c = self.occ_at(layer + eu * su + ev * sv);
            if s1 && s2 { 0 } else { 3 - (s1 as u8 + s2 as u8 + c as u8) }
        };
        corner(-1, -1) | corner(1, -1) << 2 | corner(1, 1) << 4 | corner(-1, 1) << 6
    }

    fn cube_face_key(&self, palette: &RenderPalette, p: IVec3, dir: Dir, n: IVec3, eu: IVec3, ev: IVec3) -> u64 {
        let v = self.voxels[pidx(p)];
        if v == 0 {
            return 0;
        }
        let block = palette.baked.get(u32::from(v));
        let Some(faces) = &block.cube else { return 0 };
        if block.layer == RenderLayer::Invisible {
            return 0;
        }
        let q = p + n;
        if self.occ[pidx(q)] {
            return 0;
        }
        let nv = self.voxels[pidx(q)];
        if nv == v && palette.self_culls(u32::from(v)) {
            return 0;
        }
        let translucent = block.layer == RenderLayer::Translucent;
        let ao = if translucent { 0xFF } else { self.ao(q, eu, ev) };
        face_key(&faces[dir as usize], translucent, ao)
    }

    fn cubes(&mut self, palette: &RenderPalette, out: &mut Builder) {
        for (axis, &n_axis) in AXES.iter().enumerate() {
            let (eu, ev) = (AXES[(axis + 1) % 3], AXES[(axis + 2) % 3]);
            for positive in [false, true] {
                let dir = Dir::from_axis_sign(axis, positive);
                let n = n_axis * if positive { 1 } else { -1 };
                for k in 0..CHUNK {
                    let mut any = false;
                    for v in 0..CHUNK {
                        for u in 0..CHUNK {
                            let p = n_axis * k + eu * u + ev * v;
                            let key = self.cube_face_key(palette, p, dir, n, eu, ev);
                            self.mask[(v * CHUNK + u) as usize] = key;
                            any |= key != 0;
                        }
                    }
                    if any {
                        self.greedy(out, dir, n_axis * k, eu, ev);
                    }
                }
            }
        }
    }

    fn greedy(&mut self, out: &mut Builder, dir: Dir, slice: IVec3, eu: IVec3, ev: IVec3) {
        let n = CHUNK as usize;
        for v0 in 0..n {
            let mut u0 = 0;
            while u0 < n {
                let key = self.mask[v0 * n + u0];
                if key == 0 {
                    u0 += 1;
                    continue;
                }
                let mut w = 1;
                while u0 + w < n && self.mask[v0 * n + u0 + w] == key {
                    w += 1;
                }
                let mut h = 1;
                'grow: while v0 + h < n {
                    for du in 0..w {
                        if self.mask[(v0 + h) * n + u0 + du] != key {
                            break 'grow;
                        }
                    }
                    h += 1;
                }
                for dv in 0..h {
                    self.mask[(v0 + dv) * n + u0..(v0 + dv) * n + u0 + w].fill(0);
                }
                let (face, translucent, ao) = decode_key(key);
                let pos = slice + eu * u0 as i32 + ev * v0 as i32;
                let quad = GridQuad::new(pos, dir, w as u32, h as u32, &face, ao);
                if translucent {
                    out.grid_translucent.push(quad);
                } else {
                    out.grid[dir as usize].push(quad);
                }
                u0 += w;
            }
        }
    }

    fn models(&self, palette: &RenderPalette, out: &mut Builder) {
        for y in 0..CHUNK {
            for z in 0..CHUNK {
                for x in 0..CHUNK {
                    let p = IVec3::new(x, y, z);
                    let v = self.voxels[pidx(p)];
                    if v == 0 {
                        continue;
                    }
                    let block = palette.baked.get(u32::from(v));
                    if block.layer == RenderLayer::Invisible || block.cube.is_some() {
                        continue;
                    }
                    let translucent = block.layer == RenderLayer::Translucent;
                    let base = p.as_vec3();
                    for q in &block.quads {
                        if let Some(d) = q.cullface {
                            let nb = p + IVec3::from_array(d.normal());
                            if self.occ_at(nb) || (self.voxels[pidx(nb)] == v && palette.self_culls(u32::from(v))) {
                                continue;
                            }
                        }
                        let normal = Vec3::from_array(q.normal);
                        let brightness = if q.shade { shade_for_normal(normal) } else { 1.0 };
                        let target =
                            if translucent { &mut out.model_translucent } else { &mut out.model[axis_group(normal)] };
                        for i in 0..4 {
                            let pos = base + Vec3::from_array(q.positions[i]);
                            target.push(ModelVertex::new(pos, q.uvs[i], q.texture, q.tint, brightness));
                        }
                    }
                }
            }
        }
    }
}

/// Group of a model quad: its direction when axis-aligned, else the "any" group.
fn axis_group(n: Vec3) -> usize {
    let a = n.abs();
    let (axis, value) = if a.x > 0.999 {
        (0, n.x)
    } else if a.y > 0.999 {
        (1, n.y)
    } else if a.z > 0.999 {
        (2, n.z)
    } else {
        return FACE_GROUPS - 1;
    };
    Dir::from_axis_sign(axis, value > 0.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::VoxelWorld;
    use litestudio_schematic::{BlockBox, BlockState, Structure};
    use std::sync::Arc;

    fn structure(blocks: &[(IVec3, &str)]) -> Structure {
        let mut palette = vec![BlockState::air()];
        let mut states = Vec::new();
        for (_, id) in blocks {
            let s = BlockState::simple(id);
            let i = palette.iter().position(|p| *p == s).unwrap_or_else(|| {
                palette.push(s);
                palette.len() - 1
            });
            states.push(i as u32);
        }
        let positions: Vec<IVec3> = blocks.iter().map(|b| b.0).collect();
        Structure {
            source_boxes: vec![BlockBox::enclosing(positions.iter().copied()).unwrap()],
            palette,
            positions,
            states,
            tile_entities: vec![],
            entities: vec![],
            block_ticks: vec![],
            fluid_ticks: vec![],
            version: 7,
            sub_version: Some(1),
            data_version: 0,
            metadata: Default::default(),
        }
    }

    fn mesh_all(s: &Structure, filter: VisibilityFilter) -> Vec<ChunkMesh> {
        let world = VoxelWorld::from_structure(s);
        let palette = RenderPalette::flat(&s.palette);
        let mut m = Mesher::default();
        let mut coords: Vec<_> = world.chunk_coords().collect();
        coords.sort_by_key(|c| c.to_array());
        coords.into_iter().map(|c| m.mesh(&world, &palette, &filter, c)).collect()
    }

    fn quads(meshes: &[ChunkMesh]) -> usize {
        meshes.iter().map(ChunkMesh::quad_count).sum()
    }

    #[test]
    fn single_cube_has_one_quad_per_direction_group() {
        let meshes = mesh_all(&structure(&[(IVec3::ZERO, "stone")]), VisibilityFilter::default());
        assert_eq!(quads(&meshes), 6);
        assert_eq!(meshes[0].grid_groups, [0, 1, 2, 3, 4, 5, 6, 6]);
        for (g, q) in meshes[0].grid.iter().enumerate() {
            assert_eq!(q.dir() as usize, g, "group {g} holds its own direction");
        }
    }

    #[test]
    fn solid_box_is_greedy_merged_to_six_quads() {
        let mut blocks = Vec::new();
        for x in 0..8 {
            for y in 0..4 {
                for z in 0..5 {
                    blocks.push((IVec3::new(x, y, z), "stone"));
                }
            }
        }
        let meshes = mesh_all(&structure(&blocks), VisibilityFilter::default());
        assert_eq!(quads(&meshes), 6);
        let top = meshes[0].grid.iter().find(|q| q.dir() == Dir::Up as u32).unwrap();
        // Up faces: u runs along z, v along x.
        assert_eq!(top.size(), (5, 8));
    }

    #[test]
    fn faces_across_chunk_borders_are_culled() {
        let blocks = [(IVec3::new(31, 0, 0), "stone"), (IVec3::new(32, 0, 0), "stone")];
        let meshes = mesh_all(&structure(&blocks), VisibilityFilter::default());
        assert_eq!(meshes.len(), 2);
        assert_eq!(quads(&meshes), 10);
    }

    #[test]
    fn glass_hides_glass_but_not_stone() {
        let blocks = [(IVec3::ZERO, "glass"), (IVec3::X, "glass"), (IVec3::new(2, 0, 0), "stone")];
        let m = &mesh_all(&structure(&blocks), VisibilityFilter::default())[0];
        // Glass pair: shared face and the face against stone hidden; rest merges.
        assert_eq!(m.grid_translucent.len(), 5);
        assert_eq!(m.grid.len(), 6, "stone keeps its face towards the glass");
    }

    #[test]
    fn slabs_and_plants_become_model_quads() {
        let s = structure(&[(IVec3::ZERO, "oak_slab"), (IVec3::new(2, 0, 0), "poppy")]);
        let m = &mesh_all(&s, VisibilityFilter::default())[0];
        assert!(m.grid.is_empty());
        assert_eq!(m.model.len() / 4, 6 + 4, "slab box (6 faces) + cross (2 planes × 2 sides)");
        assert_eq!(m.model_groups[FACE_GROUPS] - m.model_groups[FACE_GROUPS - 1], 4, "plant quads in the 'any' group");
    }

    #[test]
    fn region_filter_keeps_only_selected_boxes() {
        let s = structure(&[(IVec3::ZERO, "stone"), (IVec3::new(5, 0, 0), "stone"), (IVec3::new(10, 0, 0), "stone")]);
        let regions: Arc<[BlockBox]> = Arc::from(vec![
            BlockBox::new(IVec3::ZERO, IVec3::ONE),
            BlockBox::new(IVec3::new(10, 0, 0), IVec3::new(11, 1, 1)),
        ]);
        let meshes = mesh_all(&s, VisibilityFilter { regions: Some(regions), ..Default::default() });
        assert_eq!(quads(&meshes), 12);
    }

    #[test]
    fn state_filter_isolates_one_block_type() {
        let s = structure(&[(IVec3::ZERO, "stone"), (IVec3::X, "dirt"), (IVec3::new(4, 0, 0), "dirt")]);
        let mut mask = vec![false; s.palette.len()];
        mask[s.palette.iter().position(|b| b.name() == "dirt").unwrap()] = true;
        let meshes = mesh_all(&s, VisibilityFilter { states: Some(Arc::from(mask)), ..Default::default() });
        assert_eq!(quads(&meshes), 12, "two lone dirt blocks; the stone no longer hides a face");
    }

    #[test]
    fn raycast_hits_the_first_visible_block() {
        let s = structure(&[(IVec3::new(5, 0, 0), "stone"), (IVec3::new(8, 0, 0), "dirt")]);
        let world = VoxelWorld::from_structure(&s);
        let o = Vec3::new(0.5, 0.5, 0.5);
        let hit = world.raycast(o, Vec3::X, 100.0, &VisibilityFilter::default(), |_| true).unwrap();
        assert_eq!((hit.pos, hit.normal), (IVec3::new(5, 0, 0), IVec3::NEG_X));
        let only = VisibilityFilter {
            regions: Some(Arc::from(vec![BlockBox::new(IVec3::new(6, 0, 0), IVec3::new(10, 1, 1))])),
            ..Default::default()
        };
        assert_eq!(world.raycast(o, Vec3::X, 100.0, &only, |_| true).unwrap().pos.x, 8);
        assert!(world.raycast(o, Vec3::NEG_X, 100.0, &VisibilityFilter::default(), |_| true).is_none());
    }

    #[test]
    fn raycast_from_a_cell_boundary_along_an_axis() {
        let s = structure(&[(IVec3::new(5, 0, 0), "stone"), (IVec3::new(0, 0, 4), "dirt")]);
        let world = VoxelWorld::from_structure(&s);
        let filter = VisibilityFilter::default();
        // Origin exactly on boundaries of the axes the ray does not move along.
        let hit = world.raycast(Vec3::new(0.5, 0.0, 0.0), Vec3::X, 100.0, &filter, |_| true).unwrap();
        assert_eq!((hit.pos, hit.normal), (IVec3::new(5, 0, 0), IVec3::NEG_X));
        let hit = world.raycast(Vec3::new(0.0, 0.0, 0.5), Vec3::Z, 100.0, &filter, |_| true).unwrap();
        assert_eq!((hit.pos, hit.normal), (IVec3::new(0, 0, 4), IVec3::NEG_Z));
        let hit = world.raycast(Vec3::new(5.5, 0.0, 0.0), Vec3::NEG_X, 100.0, &filter, |_| true).unwrap();
        assert_eq!(hit.pos, IVec3::new(5, 0, 0), "starts inside");
    }

    #[test]
    fn layer_filter_reveals_top_faces() {
        let blocks = [(IVec3::ZERO, "stone"), (IVec3::Y, "stone")];
        let top_y = |m: &ChunkMesh| {
            m.grid.iter().filter(|q| q.dir() == Dir::Up as u32).map(|q| (q.a >> 5 & 31) + 1).max().unwrap()
        };
        let full = mesh_all(&structure(&blocks), VisibilityFilter::default());
        assert_eq!(top_y(&full[0]), 2);
        let cut = mesh_all(&structure(&blocks), VisibilityFilter { y_max: Some(0), ..Default::default() });
        assert_eq!(top_y(&cut[0]), 1, "the top face of the cut layer is meshed");
        assert_eq!(cut[0].quad_count(), 6);
    }
}
