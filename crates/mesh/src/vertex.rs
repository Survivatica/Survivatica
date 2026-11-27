//! GPU data formats shared with the renderer's shaders.
//!
//! * [`GridQuad`] (8 bytes per quad): a greedy-merged rectangle of full-cube
//!   faces, expanded to 4 vertices in the vertex shader ("vertex pulling").
//!   Textures tile once per block.
//! * [`ModelVertex`] (16 bytes per vertex): arbitrary textured geometry
//!   (stairs, plants, torches, rotated elements...).

use bytemuck::{Pod, Zeroable};
use glam::{IVec3, Vec3};

use crate::model::{CubeFace, Dir};

/// Max texture layers / tints addressable by [`GridQuad`].
pub const MAX_TEXTURES: usize = 1 << 11;
pub const MAX_TINTS: usize = 1 << 12;

/// ```text
/// a: x:5 | y:5 | z:5 | dir:3 | w-1:5 | h-1:5 | uv_rotation:2 | shade:1 | flip:1
/// b: texture:11 | tint:12 | ao:8 (2 bits per corner) | unused:1
/// ```
/// `x, y, z` is the min block of the quad inside the chunk; the face lies on
/// the block side given by `dir`. `w` runs along axis `(dir_axis + 1) % 3`,
/// `h` along `(dir_axis + 2) % 3`. AO corners are ordered (u-,v-), (u+,v-),
/// (u+,v+), (u-,v+); `flip` selects the other triangle diagonal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
#[repr(C)]
pub struct GridQuad {
    pub a: u32,
    pub b: u32,
}

impl GridQuad {
    pub fn new(pos: IVec3, dir: Dir, w: u32, h: u32, face: &CubeFace, ao: [u8; 4]) -> Self {
        debug_assert!(pos.cmpge(IVec3::ZERO).all() && pos.cmplt(IVec3::splat(32)).all());
        debug_assert!((1..=32).contains(&w) && (1..=32).contains(&h));
        let flip = u16::from(ao[0]) + u16::from(ao[2]) < u16::from(ao[1]) + u16::from(ao[3]);
        let a = pos.x as u32
            | (pos.y as u32) << 5
            | (pos.z as u32) << 10
            | (dir as u32) << 15
            | (w - 1) << 18
            | (h - 1) << 23
            | u32::from(face.uv_rotation & 3) << 28
            | u32::from(face.shade) << 30
            | u32::from(flip) << 31;
        let ao_bits = ao.iter().enumerate().fold(0u32, |acc, (i, &v)| acc | u32::from(v & 3) << (2 * i));
        let b = u32::from(face.texture) & 0x7FF | (u32::from(face.tint) & 0xFFF) << 11 | ao_bits << 23;
        Self { a, b }
    }

    pub fn dir(&self) -> u32 {
        self.a >> 15 & 7
    }

    pub fn size(&self) -> (u32, u32) {
        ((self.a >> 18 & 31) + 1, (self.a >> 23 & 31) + 1)
    }
}

/// ```text
/// pos:      3 × u16, (position in blocks + 1) × 256, relative to the chunk origin
/// texture:  u16 layer
/// uv:       2 × u16, texels × 256
/// light:    tint:12 | shade:8 (0..255 brightness) | unused:12
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
#[repr(C)]
pub struct ModelVertex {
    pub pos: [u16; 3],
    pub texture: u16,
    pub uv: [u16; 2],
    pub light: u32,
}

impl ModelVertex {
    /// `pos` in blocks relative to the chunk origin (must stay within -1..33).
    pub fn new(pos: Vec3, uv: [f32; 2], texture: u16, tint: u16, brightness: f32) -> Self {
        let p = ((pos + Vec3::ONE) * 256.0).round().clamp(Vec3::ZERO, Vec3::splat(f32::from(u16::MAX)));
        let q = |t: f32| (t * 256.0).round().clamp(0.0, f32::from(u16::MAX)) as u16;
        let shade = (brightness.clamp(0.0, 1.0) * 255.0).round() as u32;
        Self {
            pos: [p.x as u16, p.y as u16, p.z as u16],
            texture,
            uv: [q(uv[0]), q(uv[1])],
            light: u32::from(tint) & 0xFFF | shade << 12,
        }
    }
}

/// Vanilla directional shading (used when a face has `shade: true`).
pub fn shade_for_normal(n: Vec3) -> f32 {
    // Weighted like Minecraft's diffuse: up 1.0, down 0.5, north/south 0.8, east/west 0.6.
    let n = n.normalize_or_zero();
    n.x * n.x * 0.6 + n.z * n.z * 0.8 + if n.y >= 0.0 { n.y * n.y } else { n.y * n.y * 0.5 }
}

pub fn shade_for_dir(d: Dir) -> f32 {
    match d {
        Dir::Up => 1.0,
        Dir::Down => 0.5,
        Dir::North | Dir::South => 0.8,
        Dir::East | Dir::West => 0.6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_quad_packing() {
        let face = CubeFace { texture: 2047, tint: 4095, uv_rotation: 3, shade: true };
        let q = GridQuad::new(IVec3::new(31, 0, 17), Dir::North, 32, 1, &face, [3, 2, 1, 0]);
        assert_eq!(q.a & 31, 31);
        assert_eq!(q.a >> 10 & 31, 17);
        assert_eq!(q.dir(), Dir::North as u32);
        assert_eq!(q.size(), (32, 1));
        assert_eq!(q.b & 0x7FF, 2047);
        assert_eq!(q.b >> 11 & 0xFFF, 4095);
        assert_eq!(q.b >> 23 & 0xFF, 3 | 2 << 2 | 1 << 4);
    }

    #[test]
    fn model_vertex_packing() {
        let v = ModelVertex::new(Vec3::new(-0.5, 0.0, 32.0), [16.0, 0.5], 7, 3, 0.5);
        assert_eq!(v.pos, [128, 256, 33 * 256]);
        assert_eq!(v.uv, [4096, 128]);
        assert_eq!(v.light & 0xFFF, 3);
        assert_eq!(v.light >> 12 & 0xFF, 128);
    }

    #[test]
    fn vanilla_shading() {
        assert_eq!(shade_for_normal(Vec3::Y), 1.0);
        assert_eq!(shade_for_normal(Vec3::NEG_Y), 0.5);
        assert!((shade_for_normal(Vec3::X) - 0.6).abs() < 1e-6);
        assert!((shade_for_normal(Vec3::Z) - 0.8).abs() < 1e-6);
    }
}
