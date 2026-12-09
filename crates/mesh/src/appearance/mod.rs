//! Flat-colour appearance of blocks, from their names alone: the fallback
//! when no Minecraft resources are loaded (see [`flat_palette`]).

mod colors;
mod shapes;

use std::collections::HashMap;

use litestudio_schematic::BlockState;

use crate::model::{BakedBlock, BakedPalette, CubeFace, Dir, Image, ModelQuad, RenderLayer, TextureSet};

pub use colors::{Rgb, block_color};
pub use shapes::{Box16, Shape, shape_of};

/// How a block is drawn and whether it hides its neighbours' faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderKind {
    /// Not drawn (air, barrier, light, structure void...).
    Invisible,
    /// Opaque; a full-cube opaque block hides adjacent faces.
    Opaque,
    /// Alpha blended (glass, water, ice...). Faces between two blocks of the
    /// same state are hidden.
    Translucent,
}

#[derive(Debug, Clone)]
pub struct Appearance {
    pub kind: RenderKind,
    pub shape: Shape,
    /// RGBA, alpha < 255 for translucent blocks.
    pub color: [u8; 4],
}

impl Appearance {
    pub const INVISIBLE: Appearance = Appearance { kind: RenderKind::Invisible, shape: Shape::Full, color: [0; 4] };

    /// True if this block fully hides the face of a neighbour touching it.
    pub fn occludes(&self) -> bool {
        self.kind == RenderKind::Opaque && matches!(self.shape, Shape::Full)
    }

    pub fn of(state: &BlockState) -> Self {
        let name = state.name();
        if INVISIBLE.contains(&name) {
            return Self::INVISIBLE;
        }
        let rgb = block_color(name);
        let alpha = translucency(name);
        let shape = shapes::shape_of(state);
        let kind = if alpha < 255 { RenderKind::Translucent } else { RenderKind::Opaque };
        Self { kind, shape, color: [rgb[0], rgb[1], rgb[2], alpha] }
    }
}

const INVISIBLE: &[&str] =
    &["air", "cave_air", "void_air", "barrier", "light", "structure_void", "moving_piston", "bubble_column"];

fn translucency(name: &str) -> u8 {
    match name {
        "water" => 150,
        "ice" | "frosted_ice" => 190,
        "slime_block" | "honey_block" => 200,
        "tinted_glass" => 220,
        "nether_portal" | "end_gateway" => 170,
        n if n.contains("glass") => 110,
        _ => 255,
    }
}

/// Flat-colour fallback used when no Minecraft resources are available:
/// every block gets a white texture tinted with a colour derived from its name,
/// and an approximate shape (see [`shapes`]).
pub fn flat_palette(palette: &[BlockState]) -> BakedPalette {
    const SIZE: u32 = 16;
    let mut textures = TextureSet { size: SIZE, layers: Vec::new(), names: Vec::new() };
    let mut alpha_layer: HashMap<u8, u16> = HashMap::new();
    let mut tints: Vec<[u8; 3]> = vec![[255, 255, 255]];
    let mut tint_index: HashMap<[u8; 3], u16> = HashMap::new();
    let mut blocks = Vec::with_capacity(palette.len());

    for state in palette {
        let app = Appearance::of(state);
        if app.kind == RenderKind::Invisible {
            blocks.push(BakedBlock::INVISIBLE);
            continue;
        }
        let alpha = app.color[3];
        let texture = *alpha_layer.entry(alpha).or_insert_with(|| {
            textures.layers.push(Image::solid(SIZE, [255, 255, 255, alpha]));
            textures.names.push(format!("litestudio:flat/alpha_{alpha}"));
            (textures.layers.len() - 1) as u16
        });
        let rgb = [app.color[0], app.color[1], app.color[2]];
        let tint = *tint_index.entry(rgb).or_insert_with(|| {
            tints.push(rgb);
            (tints.len() - 1).min(crate::vertex::MAX_TINTS - 1) as u16
        });
        let layer = if alpha < 255 { RenderLayer::Translucent } else { RenderLayer::Solid };
        let block = match &app.shape {
            Shape::Full => {
                let face = CubeFace { texture, tint, uv_rotation: 0, shade: true };
                BakedBlock {
                    layer,
                    cube: Some([face; 6]),
                    occludes: layer == RenderLayer::Solid,
                    quads: Vec::new(),
                    color: rgb,
                }
            }
            Shape::Boxes(boxes) => {
                let quads = boxes.iter().flat_map(|b| box_quads(b, texture, tint)).collect();
                BakedBlock { layer, cube: None, occludes: false, quads, color: rgb }
            }
            Shape::Cross { height } => BakedBlock {
                layer,
                cube: None,
                occludes: false,
                quads: cross_quads(*height, texture, tint),
                color: rgb,
            },
        };
        blocks.push(block);
    }
    BakedPalette { blocks, textures, tints }
}

/// The 4 corners of the face of box `[min, max]` on side `dir`, counter-clockwise
/// seen from outside, ordered (u-,v-), (u+,v-), (u+,v+), (u-,v+) for positive
/// directions (with u, v the next two axes) and reversed for negative ones.
pub fn box_face(min: [f32; 3], max: [f32; 3], dir: Dir) -> [[f32; 3]; 4] {
    let (axis, positive) = dir.axis_sign();
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let corner = |cu: bool, cv: bool| {
        let mut p = [0.0; 3];
        p[axis] = if positive { max[axis] } else { min[axis] };
        p[u] = if cu { max[u] } else { min[u] };
        p[v] = if cv { max[v] } else { min[v] };
        p
    };
    let c = [corner(false, false), corner(true, false), corner(true, true), corner(false, true)];
    if positive { c } else { [c[0], c[3], c[2], c[1]] }
}

fn box_quads(b: &Box16, texture: u16, tint: u16) -> Vec<ModelQuad> {
    let min = b.min.map(|v| f32::from(v) / 16.0);
    let max = b.max.map(|v| f32::from(v) / 16.0);
    Dir::ALL
        .iter()
        .map(|&dir| {
            let (axis, positive) = dir.axis_sign();
            let flush = if positive { b.max[axis] == 16 } else { b.min[axis] == 0 };
            ModelQuad {
                positions: box_face(min, max, dir),
                uvs: [[0.0, 16.0], [16.0, 16.0], [16.0, 0.0], [0.0, 0.0]],
                texture,
                tint,
                shade: true,
                normal: dir.normal().map(|v| v as f32),
                cullface: flush.then_some(dir),
            }
        })
        .collect()
}

fn cross_quads(height: u8, texture: u16, tint: u16) -> Vec<ModelQuad> {
    let h = f32::from(height) / 16.0;
    let (lo, hi) = (2.0 / 16.0, 14.0 / 16.0);
    let mut quads = Vec::with_capacity(4);
    for (a, b) in [([lo, lo], [hi, hi]), ([lo, hi], [hi, lo])] {
        let p = [[a[0], 0.0, a[1]], [b[0], 0.0, b[1]], [b[0], h, b[1]], [a[0], h, a[1]]];
        // CCW normal of (a, b, b+h): (b - a) × up.
        let n = glam::Vec3::new(a[1] - b[1], 0.0, b[0] - a[0]).normalize();
        let uvs = [[0.0, 16.0], [16.0, 16.0], [16.0, 0.0], [0.0, 0.0]];
        quads.push(ModelQuad { positions: p, uvs, texture, tint, shade: false, normal: n.to_array(), cullface: None });
        let back = [p[1], p[0], p[3], p[2]];
        quads.push(ModelQuad {
            positions: back,
            uvs,
            texture,
            tint,
            shade: false,
            normal: (-n).to_array(),
            cullface: None,
        });
    }
    quads
}
