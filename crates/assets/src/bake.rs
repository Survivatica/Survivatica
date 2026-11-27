//! Baking a palette: blockstate → models → quads → [`BakedBlock`]s, with the
//! textures and tints they use.
//!
//! Full cubes become [`CubeFace`]s so the mesher can greedy-merge them. A
//! cube made of stacked full-cube elements (e.g. `grass_block`: dirt side +
//! tinted grass overlay) is flattened into one cube by compositing the face
//! textures (tint baked in), so the most common terrain blocks stay greedy.

use std::collections::HashMap;
use std::sync::Arc;

use litestudio_mesh::appearance::{Appearance, Shape, block_color};
use litestudio_mesh::model::{BakedBlock, BakedPalette, CubeFace, Dir, Image, ModelQuad, RenderLayer};
use litestudio_schematic::BlockState;

use crate::blockstate::BlockStateDef;
use crate::model::{Element, ElementRotation, Face, ModelStore, RawQuad, ResolvedModel, element_quads, world_uv};
use crate::packs::ResourcePacks;
use crate::texture::{Texture, TextureRegistry, tint_pixel};
use crate::tint::{TintTable, WATER, block_tint};

/// Blocks that never draw anything.
const INVISIBLE: &[&str] =
    &["air", "cave_air", "void_air", "barrier", "light", "structure_void", "moving_piston", "bubble_column"];

/// Alpha-blended blocks (vanilla "translucent" render type).
fn is_translucent_block(name: &str) -> bool {
    matches!(name, "water" | "ice" | "frosted_ice" | "slime_block" | "honey_block" | "tinted_glass" | "nether_portal")
        || name.contains("stained_glass")
}

const WHITE: &str = "litestudio:white";

/// Bake every palette entry. Index 0 is expected to be air.
pub fn bake_palette(packs: &ResourcePacks, palette: &[BlockState]) -> BakedPalette {
    let mut baker = Baker::new(packs);
    let blocks = palette.iter().map(|s| baker.bake(s)).collect();
    BakedPalette { blocks, textures: baker.textures.finish(), tints: baker.tints.colors }
}

pub(crate) struct Baker<'a> {
    packs: &'a ResourcePacks,
    pub models: ModelStore<'a>,
    blockstates: HashMap<String, Option<Arc<BlockStateDef>>>,
    pub textures: TextureRegistry,
    pub tints: TintTable,
}

impl<'a> Baker<'a> {
    pub fn new(packs: &'a ResourcePacks) -> Self {
        Self {
            packs,
            models: ModelStore::new(packs),
            blockstates: HashMap::new(),
            textures: TextureRegistry::default(),
            tints: TintTable::default(),
        }
    }

    fn blockstate(&mut self, state: &BlockState) -> Option<Arc<BlockStateDef>> {
        let id = state.id().to_owned();
        if let Some(d) = self.blockstates.get(&id) {
            return d.clone();
        }
        let def = self
            .packs
            .read_json(&crate::id::asset_path("blockstates", &id, "json"))
            .and_then(|v| BlockStateDef::parse(&v))
            .map(Arc::new);
        if def.is_none() {
            log::debug!("no blockstate definition for {id}");
        }
        self.blockstates.insert(id, def.clone());
        def
    }

    pub fn bake(&mut self, state: &BlockState) -> BakedBlock {
        let name = state.name();
        if INVISIBLE.contains(&name) {
            return BakedBlock::INVISIBLE;
        }
        if let Some(b) = self.fluid(state) {
            return b;
        }
        let (mut quads, particle) = self.model_quads(state);
        if quads.is_empty() {
            quads = self.fallback_quads(state, particle);
        }
        if quads.is_empty() {
            return BakedBlock::INVISIBLE;
        }
        self.finish(state, &quads)
    }

    /// Quads from the blockstate's models, and the first model's particle texture.
    fn model_quads(&mut self, state: &BlockState) -> (Vec<RawQuad>, Option<String>) {
        let Some(def) = self.blockstate(state) else { return (Vec::new(), None) };
        let mut quads = Vec::new();
        let mut particle = None;
        let refs = def.resolve(state);
        if refs.is_empty() {
            // Usually a state missing properties: still pick a sensible texture.
            let particle =
                def.first_model().and_then(|m| self.models.get(&m.model)).and_then(|m| m.texture("#particle"));
            return (Vec::new(), particle);
        }
        for r in refs {
            let Some(model) = self.models.get(&r.model) else {
                log::debug!("missing model {}", r.model);
                continue;
            };
            if particle.is_none() {
                particle = model.texture("#particle");
            }
            for el in &model.elements {
                quads.extend(element_quads(el, &model, r.x, r.y, r.uvlock));
            }
        }
        (quads, particle)
    }

    /// Geometry for blocks drawn by block-entity renderers (chests, signs, beds,
    /// banners, heads...) or with missing models: the approximate shape used by
    /// the flat-colour viewer, textured with a representative texture.
    fn fallback_quads(&mut self, state: &BlockState, particle: Option<String>) -> Vec<RawQuad> {
        let texture = match entity_texture(state.name()) {
            Some(t) => Some(t),
            None if is_head(state.name()) => None,
            None => particle,
        }
        .filter(|t| self.textures.get(self.packs, t).is_some())
        .unwrap_or_else(|| WHITE.to_owned());
        let model = ResolvedModel { textures: [("t".to_owned(), texture)].into_iter().collect(), ..Default::default() };
        let all_faces = |cull: bool| -> Vec<(Dir, Face)> {
            Dir::ALL
                .iter()
                .map(|&d| {
                    (d, Face { uv: None, texture: "#t".into(), cullface: cull.then_some(d), rotation: 0, tintindex: 0 })
                })
                .collect()
        };
        let elements: Vec<Element> = match Appearance::of(state).shape {
            Shape::Full => {
                vec![Element { from: [0.0; 3], to: [16.0; 3], rotation: None, shade: true, faces: all_faces(true) }]
            }
            Shape::Boxes(boxes) => boxes
                .iter()
                .map(|b| Element {
                    from: b.min.map(f32::from),
                    to: b.max.map(f32::from),
                    rotation: None,
                    shade: true,
                    faces: all_faces(false),
                })
                .collect(),
            Shape::Cross { height } => {
                let h = f32::from(height);
                let face = |d| (d, Face { uv: None, texture: "#t".into(), cullface: None, rotation: 0, tintindex: 0 });
                let rotation = Some(ElementRotation { origin: [8.0; 3], axis: 1, angle: 45.0, rescale: true });
                vec![
                    Element {
                        from: [0.8, 0.0, 8.0],
                        to: [15.2, h, 8.0],
                        rotation,
                        shade: false,
                        faces: vec![face(Dir::North), face(Dir::South)],
                    },
                    Element {
                        from: [8.0, 0.0, 0.8],
                        to: [8.0, h, 15.2],
                        rotation,
                        shade: false,
                        faces: vec![face(Dir::West), face(Dir::East)],
                    },
                ]
            }
        };
        elements.iter().flat_map(|el| element_quads(el, &model, 0, 0, false)).collect()
    }

    fn fluid(&mut self, state: &BlockState) -> Option<BakedBlock> {
        let (texture, layer, tint) = match state.name() {
            "water" => ("minecraft:block/water_still", RenderLayer::Translucent, self.tints.index(WATER)),
            "lava" => ("minecraft:block/lava_still", RenderLayer::Solid, 0),
            _ => return None,
        };
        let layer_index = self.textures.get(self.packs, texture).unwrap_or_else(|| self.textures.white());
        let face = CubeFace { texture: layer_index, tint, uv_rotation: 0, shade: true };
        let avg = self.textures.texture(layer_index).average;
        let color = apply_tint(avg, self.tints.colors[tint as usize]);
        Some(BakedBlock {
            layer,
            cube: Some([face; 6]),
            occludes: layer == RenderLayer::Solid,
            quads: Vec::new(),
            color,
        })
    }

    /// (texture layer, tint index) of a quad.
    fn quad_material(&mut self, state: &BlockState, q: &RawQuad) -> (u16, u16) {
        let texture = q.texture.as_deref().filter(|t| *t != WHITE).and_then(|t| self.textures.get(self.packs, t));
        match texture {
            Some(layer) => {
                let tint = if q.tintindex >= 0 { block_tint(state).map_or(0, |c| self.tints.index(c)) } else { 0 };
                (layer, tint)
            }
            // Flat colour: white texture tinted with the block's name colour.
            None => (self.textures.white(), self.tints.index(block_color(state.name()))),
        }
    }

    fn finish(&mut self, state: &BlockState, quads: &[RawQuad]) -> BakedBlock {
        let materials: Vec<(u16, u16)> = quads.iter().map(|q| self.quad_material(state, q)).collect();
        let color = self.average_color(&materials);
        let cube = self.cube_faces(quads, &materials);
        let used: Vec<u16> = match &cube {
            Some(faces) => faces.iter().map(|f| f.texture).collect(),
            None => materials.iter().map(|m| m.0).collect(),
        };
        let layer = self.render_layer(state.name(), &used);
        let quads = if cube.is_some() {
            Vec::new()
        } else {
            quads
                .iter()
                .zip(&materials)
                .map(|(q, &(texture, tint))| ModelQuad {
                    positions: q.positions.map(|p| p.map(|c| c / 16.0)),
                    uvs: q.uvs,
                    texture,
                    tint,
                    shade: q.shade,
                    normal: q.normal,
                    cullface: q.cullface,
                })
                .collect()
        };
        BakedBlock { layer, occludes: cube.is_some() && layer == RenderLayer::Solid, cube, quads, color }
    }

    fn render_layer(&self, name: &str, textures: &[u16]) -> RenderLayer {
        if is_translucent_block(name) {
            return RenderLayer::Translucent;
        }
        let ts = textures.iter().map(|&t| self.textures.texture(t));
        let (mut cutout, mut translucent) = (false, false);
        for t in ts {
            // Resource packs may make other blocks translucent; vanilla cutout
            // textures only have a few antialiased texels.
            translucent |= t.partial_fraction > 0.25;
            cutout |= t.has_transparent || t.partial_fraction > 0.0;
        }
        if translucent {
            RenderLayer::Translucent
        } else if cutout {
            RenderLayer::Cutout
        } else {
            RenderLayer::Solid
        }
    }

    fn average_color(&self, materials: &[(u16, u16)]) -> [u8; 3] {
        let mut counts: HashMap<(u16, u16), usize> = HashMap::new();
        for m in materials {
            *counts.entry(*m).or_default() += 1;
        }
        let Some((&(texture, tint), _)) = counts.iter().max_by_key(|(k, n)| (**n, std::cmp::Reverse(**k))) else {
            return [0; 3];
        };
        apply_tint(self.textures.texture(texture).average, self.tints.colors[tint as usize])
    }

    /// `Some` if the quads form exactly a full cube with full-face, uv-tiled faces.
    /// Several stacked faces per side are composited into one texture.
    fn cube_faces(&mut self, quads: &[RawQuad], materials: &[(u16, u16)]) -> Option<[CubeFace; 6]> {
        let mut per_dir: [Vec<(usize, u8)>; 6] = Default::default();
        for (i, q) in quads.iter().enumerate() {
            let dir = q.dir?;
            if q.cullface != Some(dir) || !covers_full_face(q, dir) {
                return None;
            }
            per_dir[dir as usize].push((i, uv_rotation(q, dir)?));
        }
        if per_dir.iter().any(Vec::is_empty) {
            return None;
        }
        let mut faces = [CubeFace { texture: 0, tint: 0, uv_rotation: 0, shade: true }; 6];
        for (d, list) in per_dir.iter().enumerate() {
            let shade = quads[list[0].0].shade;
            faces[d] = if let [(i, rot)] = list[..] {
                CubeFace { texture: materials[i].0, tint: materials[i].1, uv_rotation: rot, shade }
            } else {
                let layers: Vec<(u16, u16, u8)> =
                    list.iter().map(|&(i, rot)| (materials[i].0, materials[i].1, rot)).collect();
                CubeFace { texture: self.composite(&layers), tint: 0, uv_rotation: 0, shade }
            };
        }
        Some(faces)
    }

    /// Stack face textures (first at the bottom), each rotated to the canonical
    /// orientation and with its tint baked in.
    fn composite(&mut self, layers: &[(u16, u16, u8)]) -> u16 {
        let name = layers
            .iter()
            .map(|&(t, tint, rot)| format!("{}@{rot}#{:02x?}", self.textures.name(t), self.tints.colors[tint as usize]))
            .collect::<Vec<_>>()
            .join("+");
        let name = format!("litestudio:composite/{name}");
        let size = layers.iter().map(|&(t, _, _)| self.textures.texture(t).image.width).max().unwrap_or(16);
        let mut out = Image::new(size, size);
        for &(t, tint, rot) in layers {
            let src = &self.textures.texture(t).image;
            let tint = self.tints.colors[tint as usize];
            for y in 0..size {
                for x in 0..size {
                    let u = (x as f32 + 0.5) * 16.0 / size as f32;
                    let v = (y as f32 + 0.5) * 16.0 / size as f32;
                    let [su, sv] = rotate_uv([u, v], rot);
                    let sx = ((su / 16.0 * src.width as f32) as u32).min(src.width - 1);
                    let sy = ((sv / 16.0 * src.height as f32) as u32).min(src.height - 1);
                    let s = ((sy * src.width + sx) * 4) as usize;
                    let mut px = [src.pixels[s], src.pixels[s + 1], src.pixels[s + 2], src.pixels[s + 3]];
                    tint_pixel(&mut px, tint);
                    let d = ((y * size + x) * 4) as usize;
                    blend_over(&mut out.pixels[d..d + 4], px);
                }
            }
        }
        self.textures.insert(name, Texture::from_image(out))
    }
}

/// `R(u, v) = (v, 16 - u)`, applied `rot` times: the texture coordinate a
/// [`CubeFace`] with `uv_rotation = rot` uses at canonical coordinate (u, v).
pub fn rotate_uv(uv: [f32; 2], rot: u8) -> [f32; 2] {
    let mut p = uv;
    for _ in 0..rot % 4 {
        p = [p[1], 16.0 - p[0]];
    }
    p
}

fn covers_full_face(q: &RawQuad, dir: Dir) -> bool {
    let (axis, positive) = dir.axis_sign();
    let plane = if positive { 16.0 } else { 0.0 };
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    q.positions.iter().all(|p| near(p[axis], plane))
        && (0..3).filter(|&a| a != axis).all(|a| {
            let lo = q.positions.iter().map(|p| p[a]).fold(f32::MAX, f32::min);
            let hi = q.positions.iter().map(|p| p[a]).fold(f32::MIN, f32::max);
            near(lo, 0.0) && near(hi, 16.0)
        })
}

/// Rotation r such that every corner's uv equals `rotate_uv(world_uv(corner), r)`.
fn uv_rotation(q: &RawQuad, dir: Dir) -> Option<u8> {
    (0..4u8).find(|&r| {
        q.positions.iter().zip(&q.uvs).all(|(p, uv)| {
            let want = rotate_uv(world_uv(dir, *p), r);
            (want[0] - uv[0]).abs() < 1e-3 && (want[1] - uv[1]).abs() < 1e-3
        })
    })
}

fn blend_over(dst: &mut [u8], src: [u8; 4]) {
    let a = u32::from(src[3]);
    if a == 0 {
        return;
    }
    let da = u32::from(dst[3]);
    let out_a = a + da * (255 - a) / 255;
    for c in 0..3 {
        let s = u32::from(src[c]) * a;
        let d = u32::from(dst[c]) * da * (255 - a) / 255;
        dst[c] = ((s + d) / out_a.max(1)) as u8;
    }
    dst[3] = out_a as u8;
}

fn apply_tint(c: [u8; 3], tint: [u8; 3]) -> [u8; 3] {
    [0, 1, 2].map(|i| ((u16::from(c[i]) * u16::from(tint[i])) / 255) as u8)
}

fn is_head(name: &str) -> bool {
    name.ends_with("_head") || name.ends_with("_skull")
}

/// Texture standing in for a block-entity model.
fn entity_texture(name: &str) -> Option<String> {
    let block = |t: &str| Some(format!("minecraft:block/{t}"));
    if matches!(name, "chest" | "trapped_chest") {
        return block("oak_planks");
    }
    if name == "ender_chest" {
        return block("obsidian");
    }
    if let Some(stage) = name.strip_prefix("waxed_").unwrap_or(name).strip_suffix("copper_chest") {
        let texture = if stage.is_empty() { "copper_block".to_owned() } else { format!("{stage}copper") };
        return block(&texture);
    }
    if name == "decorated_pot" {
        return block("terracotta");
    }
    for suffix in ["_wall_hanging_sign", "_hanging_sign", "_wall_sign", "_sign"] {
        if let Some(wood) = name.strip_suffix(suffix) {
            return block(&format!("{wood}_planks"));
        }
    }
    for suffix in ["_wall_banner", "_banner", "_bed"] {
        if let Some(color) = name.strip_suffix(suffix) {
            return block(&format!("{color}_wool"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::test_support::{pack, png};

    fn cube_pack() -> ResourcePacks {
        pack(&[
            ("minecraft/blockstates/stone.json", br#"{"variants":{"":{"model":"block/stone"}}}"#),
            (
                "minecraft/blockstates/furnace.json",
                br#"{"variants":{"facing=north":{"model":"block/furnace"},"facing=east":{"model":"block/furnace","y":90}}}"#,
            ),
            ("minecraft/blockstates/glass.json", br#"{"variants":{"":{"model":"block/glass"}}}"#),
            ("minecraft/blockstates/grass_block.json", br#"{"variants":{"":{"model":"block/grass_block"}}}"#),
            ("minecraft/blockstates/oak_slab.json", br#"{"variants":{"type=bottom":{"model":"block/slab"}}}"#),
            ("minecraft/blockstates/chest.json", br#"{"variants":{"":{"model":"block/chest"}}}"#),
            ("minecraft/models/block/chest.json", br#"{"textures":{"particle":"block/oak_planks"}}"#),
            (
                "minecraft/models/block/cube.json",
                br##"{"elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{
                "down":{"texture":"#down","cullface":"down"},"up":{"texture":"#up","cullface":"up"},
                "north":{"texture":"#north","cullface":"north"},"south":{"texture":"#south","cullface":"south"},
                "west":{"texture":"#west","cullface":"west"},"east":{"texture":"#east","cullface":"east"}}}]}"##,
            ),
            (
                "minecraft/models/block/cube_all.json",
                br##"{"parent":"block/cube","textures":{"down":"#all","up":"#all","north":"#all","south":"#all","west":"#all","east":"#all"}}"##,
            ),
            ("minecraft/models/block/stone.json", br#"{"parent":"block/cube_all","textures":{"all":"block/stone"}}"#),
            ("minecraft/models/block/glass.json", br#"{"parent":"block/cube_all","textures":{"all":"block/glass"}}"#),
            (
                "minecraft/models/block/furnace.json",
                br#"{"parent":"block/cube","textures":{"down":"block/stone","up":"block/stone","north":"block/front","south":"block/stone","west":"block/stone","east":"block/stone"}}"#,
            ),
            (
                "minecraft/models/block/grass_block.json",
                br##"{"textures":{"bottom":"block/stone","top":"block/top","side":"block/stone","overlay":"block/overlay"},
                "elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{
                "down":{"texture":"#bottom","cullface":"down"},"up":{"texture":"#top","cullface":"up","tintindex":0},
                "north":{"texture":"#side","cullface":"north"},"south":{"texture":"#side","cullface":"south"},
                "west":{"texture":"#side","cullface":"west"},"east":{"texture":"#side","cullface":"east"}}},
                {"from":[0,0,0],"to":[16,16,16],"faces":{
                "north":{"texture":"#overlay","cullface":"north","tintindex":0},"south":{"texture":"#overlay","cullface":"south","tintindex":0},
                "west":{"texture":"#overlay","cullface":"west","tintindex":0},"east":{"texture":"#overlay","cullface":"east","tintindex":0}}}]}"##,
            ),
            (
                "minecraft/models/block/slab.json",
                br##"{"textures":{"t":"block/stone"},"elements":[{"from":[0,0,0],"to":[16,8,16],"faces":{
                "down":{"texture":"#t","cullface":"down"},"up":{"texture":"#t"},"north":{"texture":"#t","cullface":"north"}}}]}"##,
            ),
            ("minecraft/textures/block/stone.png", &png([120, 120, 120, 255])),
            ("minecraft/textures/block/front.png", &png([200, 0, 0, 255])),
            ("minecraft/textures/block/top.png", &png([200, 200, 200, 255])),
            ("minecraft/textures/block/overlay.png", &png([0, 0, 0, 0])),
            ("minecraft/textures/block/glass.png", &png([255, 255, 255, 0])),
            ("minecraft/textures/block/oak_planks.png", &png([160, 130, 80, 255])),
        ])
    }

    fn bake_one(p: &ResourcePacks, state: BlockState) -> (BakedBlock, BakedPalette) {
        let pal = bake_palette(p, &[BlockState::air(), state]);
        (pal.blocks[1].clone(), pal)
    }

    #[test]
    fn full_cubes_are_detected_and_occlude() {
        let p = cube_pack();
        let (b, pal) = bake_one(&p, BlockState::simple("stone"));
        let faces = b.cube.unwrap();
        assert!(b.occludes && b.quads.is_empty() && b.layer == RenderLayer::Solid);
        assert!(
            faces
                .iter()
                .all(|f| f.uv_rotation == 0 && pal.textures.names[f.texture as usize] == "minecraft:block/stone")
        );
        assert_eq!(b.color, [120, 120, 120]);
        assert_eq!(pal.blocks[0], BakedBlock::INVISIBLE);
    }

    #[test]
    fn rotated_cube_moves_the_front_face() {
        let p = cube_pack();
        let (b, pal) = bake_one(&p, BlockState::new("furnace", [("facing", "east")]));
        let faces = b.cube.unwrap();
        assert_eq!(pal.textures.names[faces[Dir::East as usize].texture as usize], "minecraft:block/front");
        assert_eq!(pal.textures.names[faces[Dir::North as usize].texture as usize], "minecraft:block/stone");
    }

    #[test]
    fn transparent_textures_make_cutout_blocks_that_do_not_occlude() {
        let p = cube_pack();
        let (b, _) = bake_one(&p, BlockState::simple("glass"));
        assert_eq!(b.layer, RenderLayer::Cutout);
        assert!(b.cube.is_some() && !b.occludes);
    }

    #[test]
    fn overlay_cube_is_composited_with_tint() {
        let p = cube_pack();
        let (b, pal) = bake_one(&p, BlockState::simple("grass_block"));
        let faces = b.cube.expect("grass block stays a cube");
        assert!(b.occludes);
        let north = faces[Dir::North as usize];
        assert!(pal.textures.names[north.texture as usize].starts_with("litestudio:composite/"));
        assert_eq!(north.tint, 0);
        assert_eq!(pal.tints[faces[Dir::Up as usize].tint as usize], crate::tint::GRASS);
    }

    #[test]
    fn partial_models_become_quads_with_cullfaces() {
        let p = cube_pack();
        let (b, _) = bake_one(&p, BlockState::new("oak_slab", [("type", "bottom")]));
        assert!(b.cube.is_none() && !b.occludes);
        assert_eq!(b.quads.len(), 3);
        let top = b.quads.iter().find(|q| q.normal == [0.0, 1.0, 0.0]).unwrap();
        assert!(top.positions.iter().all(|p| p[1] == 0.5));
        assert_eq!(top.cullface, None);
    }

    #[test]
    fn entity_blocks_and_unknown_blocks_fall_back() {
        let p = cube_pack();
        let (chest, pal) = bake_one(&p, BlockState::new("chest", [("facing", "north")]));
        assert!(!chest.quads.is_empty() && chest.cube.is_none());
        assert_eq!(pal.textures.names[chest.quads[0].texture as usize], "minecraft:block/oak_planks");
        let (modded, pal) = bake_one(&p, BlockState::simple("mymod:thing"));
        let face = modded.cube.unwrap()[0];
        assert_eq!(pal.textures.names[face.texture as usize], WHITE);
        assert_ne!(face.tint, 0, "flat colour comes from the tint");
    }

    #[test]
    fn uv_rotation_convention() {
        assert_eq!(rotate_uv([0.0, 0.0], 1), [0.0, 16.0]);
        assert_eq!(rotate_uv([3.0, 5.0], 4), [3.0, 5.0]);
    }
}
