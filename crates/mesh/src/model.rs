//! Baked block geometry: the contract between whoever knows what blocks look
//! like (the `litestudio-assets` crate with real Minecraft resources, or the
//! flat-colour fallback in [`crate::appearance`]) and the mesher.
//!
//! Conventions (same as Minecraft models): x = east, y = up, z = south,
//! block space is `0.0..=1.0` per axis, texture space is texels `0.0..=16.0`
//! (u to the right, v down), independent of the actual texture resolution.

/// A face direction (also used for `cullface`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Dir {
    /// +X
    East = 0,
    /// -X
    West = 1,
    /// +Y
    Up = 2,
    /// -Y
    Down = 3,
    /// +Z
    South = 4,
    /// -Z
    North = 5,
}

impl Dir {
    pub const ALL: [Dir; 6] = [Dir::East, Dir::West, Dir::Up, Dir::Down, Dir::South, Dir::North];

    pub fn normal(self) -> [i32; 3] {
        match self {
            Dir::East => [1, 0, 0],
            Dir::West => [-1, 0, 0],
            Dir::Up => [0, 1, 0],
            Dir::Down => [0, -1, 0],
            Dir::South => [0, 0, 1],
            Dir::North => [0, 0, -1],
        }
    }

    /// Axis index (0 = x, 1 = y, 2 = z) and whether the direction is positive.
    pub fn axis_sign(self) -> (usize, bool) {
        match self {
            Dir::East => (0, true),
            Dir::West => (0, false),
            Dir::Up => (1, true),
            Dir::Down => (1, false),
            Dir::South => (2, true),
            Dir::North => (2, false),
        }
    }

    pub fn from_axis_sign(axis: usize, positive: bool) -> Self {
        match (axis, positive) {
            (0, true) => Dir::East,
            (0, false) => Dir::West,
            (1, true) => Dir::Up,
            (1, false) => Dir::Down,
            (_, true) => Dir::South,
            (_, false) => Dir::North,
        }
    }

    /// Minecraft JSON name ("down", "up", "north", "south", "west", "east").
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "east" => Dir::East,
            "west" => Dir::West,
            "up" => Dir::Up,
            "down" => Dir::Down,
            "south" => Dir::South,
            "north" => Dir::North,
            _ => return None,
        })
    }
}

/// Which pass draws a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderLayer {
    /// Nothing to draw (air, barrier, light, structure void...).
    Invisible,
    /// Fully opaque.
    Solid,
    /// Alpha-tested: texels with alpha < 0.5 are discarded (leaves, glass panes,
    /// plants, rails, torches...).
    Cutout,
    /// Alpha-blended (water, ice, stained glass, slime, honey...).
    Translucent,
}

/// One face of a full-cube model, eligible for greedy merging.
///
/// The face covers the whole block side with texture coordinates `0..16`
/// (possibly rotated by `uv_rotation` quarter turns clockwise), so adjacent
/// faces with the same `CubeFace` can be merged into one tiled quad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CubeFace {
    pub texture: u16,
    /// Index into [`BakedPalette::tints`] (0 = no tint / white).
    pub tint: u16,
    /// 0..=3 quarter turns.
    pub uv_rotation: u8,
    /// Minecraft's per-element `shade` flag (false = full bright).
    pub shade: bool,
}

/// An arbitrary textured quad (non-cube geometry, rotated elements, partial faces).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelQuad {
    /// Corners in block space, counter-clockwise when seen from the front.
    pub positions: [[f32; 3]; 4],
    /// Texture coordinates in texels (0..16) for each corner.
    pub uvs: [[f32; 2]; 4],
    pub texture: u16,
    pub tint: u16,
    pub shade: bool,
    /// Face normal (unit length), used for directional shading.
    pub normal: [f32; 3],
    /// Skip this quad when the neighbour in that direction occludes.
    pub cullface: Option<Dir>,
}

/// How one palette entry is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct BakedBlock {
    pub layer: RenderLayer,
    /// `Some` when the model is exactly a full cube: faces per [`Dir`] index
    /// (`Dir as usize`). Such blocks are greedy-meshed.
    pub cube: Option<[CubeFace; 6]>,
    /// True if this block hides the faces of neighbours touching it (solid full cube).
    pub occludes: bool,
    /// Geometry for non-cube models (empty when `cube` is `Some`).
    pub quads: Vec<ModelQuad>,
    /// Representative colour (average of the main texture, tinted), for
    /// palette swatches and far-away rendering. sRGB.
    pub color: [u8; 3],
}

impl BakedBlock {
    pub const INVISIBLE: BakedBlock =
        BakedBlock { layer: RenderLayer::Invisible, cube: None, occludes: false, quads: Vec::new(), color: [0; 3] };
}

/// A square RGBA8 (sRGB) image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Image {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, pixels: vec![0; (width * height * 4) as usize] }
    }

    pub fn solid(size: u32, rgba: [u8; 4]) -> Self {
        Self { width: size, height: size, pixels: rgba.repeat((size * size) as usize) }
    }
}

/// All textures referenced by a [`BakedPalette`], as layers of a texture array.
#[derive(Debug, Clone, Default)]
pub struct TextureSet {
    /// Edge length of every layer in pixels (all layers share it).
    pub size: u32,
    /// One image per layer, `size × size`.
    pub layers: Vec<Image>,
    /// Resource name of each layer (e.g. `minecraft:block/stone`), for debugging.
    pub names: Vec<String>,
}

/// Everything the mesher needs to draw a schematic: one [`BakedBlock`] per
/// palette entry plus the textures and tint colours they reference.
#[derive(Debug, Clone, Default)]
pub struct BakedPalette {
    pub blocks: Vec<BakedBlock>,
    pub textures: TextureSet,
    /// Tint colours (sRGB); index 0 is white (no tint).
    pub tints: Vec<[u8; 3]>,
}

impl BakedPalette {
    #[inline]
    pub fn get(&self, state: u32) -> &BakedBlock {
        &self.blocks[state as usize]
    }

    #[inline]
    pub fn occludes(&self, state: u32) -> bool {
        self.blocks[state as usize].occludes
    }

    /// Multiply the colours of the entries `from..` by `color` (sRGB), e.g.
    /// to tell "planned" blocks from built ones. Each tint they use gets a
    /// tinted copy (past the 4096 tints the mesher can address, faces keep
    /// their own tint).
    pub fn tint_entries(&mut self, from: usize, color: [u8; 3]) {
        const MAX_TINTS: usize = 4096;
        let mul =
            |c: [u8; 3]| -> [u8; 3] { std::array::from_fn(|i| (u16::from(c[i]) * u16::from(color[i]) / 255) as u8) };
        let mut remap: Vec<Option<u16>> = vec![None; self.tints.len()];
        let tints = &mut self.tints;
        let mut get = |t: u16| -> u16 {
            match remap.get(t as usize) {
                Some(Some(n)) => *n,
                Some(None) if tints.len() < MAX_TINTS => {
                    tints.push(mul(tints[t as usize]));
                    let n = (tints.len() - 1) as u16;
                    remap[t as usize] = Some(n);
                    n
                }
                _ => t,
            }
        };
        for b in self.blocks.iter_mut().skip(from) {
            if let Some(cube) = &mut b.cube {
                for f in cube.iter_mut() {
                    f.tint = get(f.tint);
                }
            }
            for q in &mut b.quads {
                q.tint = get(q.tint);
            }
            b.color = mul(b.color);
        }
    }
}
