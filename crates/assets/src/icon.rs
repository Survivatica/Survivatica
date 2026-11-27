//! Inventory-style icons rendered on the CPU: flat sprites for items, and an
//! isometric view (the model's `display.gui` transform) for block items.

use litestudio_mesh::model::{BakedBlock, Dir, Image, TextureSet};
use litestudio_schematic::BlockState;
use serde_json::Value;

use crate::bake::{Baker, rotate_uv};
use crate::id;
use crate::model::{ModelStore, Transform, element_quads, world_uv};
use crate::packs::ResourcePacks;
use crate::texture::{TextureRegistry, resize, tint_pixel};
use crate::tint::GRASS;

/// Supersampling factor for 3D icons.
const SS: u32 = 2;

/// A quad ready to rasterize (model units 0..16).
struct IconQuad<'a> {
    positions: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
    texture: &'a Image,
    tint: [u8; 3],
    shade: bool,
}

/// Icon of an item as shown in the inventory, `size × size` pixels.
pub fn item_icon(packs: &ResourcePacks, item_id: &str, size: u32) -> Option<Image> {
    let item_id = id::normalize(item_id);
    let definition = packs.read_json(&id::asset_path("items", &item_id, "json"));
    let (model_id, tints) = match definition.as_ref().and_then(|d| d.get("model")).and_then(item_model) {
        Some(ItemModel::Model { model, tints }) => (model, tints),
        Some(ItemModel::Special) => return block_icon(packs, &BlockState::simple(&item_id), size),
        None if definition.is_some() => return None,
        None => {
            let (ns, path) = id::split(&item_id);
            (format!("{ns}:item/{path}"), Vec::new())
        }
    };
    let mut models = ModelStore::new(packs);
    let model = models.get(&model_id)?;
    let mut textures = TextureRegistry::default();

    if model.elements.is_empty() {
        if !model.generated && !model.textures.contains_key("layer0") {
            // Builtin entity models (chests, beds, heads...): draw the block.
            return block_icon(packs, &BlockState::simple(&item_id), size);
        }
        let mut layers = Vec::new();
        for i in 0.. {
            let Some(tex) = model.texture(&format!("#layer{i}")) else { break };
            if let Some(layer) = textures.get(packs, &tex) {
                layers.push((layer, tints.get(i).copied().unwrap_or([255; 3])));
            }
        }
        if layers.is_empty() {
            return None;
        }
        return Some(flat_icon(&textures, &layers, size));
    }

    let mut quads = Vec::new();
    for el in &model.elements {
        for q in element_quads(el, &model, 0, 0, false) {
            let Some(layer) = q.texture.as_deref().and_then(|t| textures.get(packs, t)) else { continue };
            let tint =
                if q.tintindex >= 0 { tints.get(q.tintindex as usize).copied().unwrap_or([255; 3]) } else { [255; 3] };
            quads.push((q.positions, q.uvs, layer, tint, q.shade));
        }
    }
    let icon_quads: Vec<IconQuad> = quads
        .iter()
        .map(|(positions, uvs, layer, tint, shade)| IconQuad {
            positions: *positions,
            uvs: *uvs,
            texture: &textures.texture(*layer).image,
            tint: *tint,
            shade: *shade,
        })
        .collect();
    Some(render_3d(&icon_quads, model.gui.unwrap_or(Transform::BLOCK_GUI), size))
}

/// Isometric icon of a block state (baked geometry, default block GUI view).
pub fn block_icon(packs: &ResourcePacks, state: &BlockState, size: u32) -> Option<Image> {
    let mut baker = Baker::new(packs);
    let block = baker.bake(state);
    let tints = baker.tints.colors.clone();
    let textures = baker.textures.finish();
    icon_from_baked(&block, &textures, &tints, size)
}

fn icon_from_baked(block: &BakedBlock, textures: &TextureSet, tints: &[[u8; 3]], size: u32) -> Option<Image> {
    let mut quads = Vec::new();
    if let Some(faces) = &block.cube {
        for d in Dir::ALL {
            let f = faces[d as usize];
            let corners = full_face(d);
            quads.push(IconQuad {
                positions: corners,
                uvs: corners.map(|p| rotate_uv(world_uv(d, p), f.uv_rotation)),
                texture: &textures.layers[f.texture as usize],
                tint: tints[f.tint as usize],
                shade: f.shade,
            });
        }
    }
    for q in &block.quads {
        quads.push(IconQuad {
            positions: q.positions.map(|p| p.map(|c| c * 16.0)),
            uvs: q.uvs,
            texture: &textures.layers[q.texture as usize],
            tint: tints[q.tint as usize],
            shade: q.shade,
        });
    }
    (!quads.is_empty()).then(|| render_3d(&quads, Transform::BLOCK_GUI, size))
}

/// Corners of a full block face, counter-clockwise from outside.
fn full_face(d: Dir) -> [[f32; 3]; 4] {
    let (o, l) = (0.0, 16.0);
    match d {
        Dir::Down => [[o, o, l], [o, o, o], [l, o, o], [l, o, l]],
        Dir::Up => [[o, l, o], [o, l, l], [l, l, l], [l, l, o]],
        Dir::North => [[l, l, o], [l, o, o], [o, o, o], [o, l, o]],
        Dir::South => [[o, l, l], [o, o, l], [l, o, l], [l, l, l]],
        Dir::West => [[o, l, o], [o, o, o], [o, o, l], [o, l, l]],
        Dir::East => [[l, l, l], [l, o, l], [l, o, o], [l, l, o]],
    }
}

enum ItemModel {
    Model {
        model: String,
        tints: Vec<[u8; 3]>,
    },
    /// Drawn by a special renderer (chest, bed, banner, head...).
    Special,
}

/// Pick the default model of a 1.21.4+ item definition.
fn item_model(v: &Value) -> Option<ItemModel> {
    let ty = v.get("type")?.as_str()?;
    match ty.trim_start_matches("minecraft:") {
        "model" => Some(ItemModel::Model {
            model: id::normalize(v.get("model")?.as_str()?),
            tints: v
                .get("tints")
                .and_then(Value::as_array)
                .map(|t| t.iter().map(item_tint).collect())
                .unwrap_or_default(),
        }),
        "condition" => v.get("on_false").and_then(item_model).or_else(|| v.get("on_true").and_then(item_model)),
        "select" => v
            .get("fallback")
            .and_then(item_model)
            .or_else(|| v.get("cases")?.as_array()?.first()?.get("model").and_then(item_model)),
        "range_dispatch" => v
            .get("fallback")
            .and_then(item_model)
            .or_else(|| v.get("entries")?.as_array()?.first()?.get("model").and_then(item_model)),
        "composite" => v.get("models")?.as_array()?.first().and_then(item_model),
        "special" => Some(ItemModel::Special),
        _ => None,
    }
}

fn argb(v: i64) -> [u8; 3] {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

fn item_tint(v: &Value) -> [u8; 3] {
    let ty = v.get("type").and_then(Value::as_str).unwrap_or_default().trim_start_matches("minecraft:");
    match ty {
        "constant" => v.get("value").and_then(Value::as_i64).map_or([255; 3], argb),
        "grass" => GRASS,
        _ => v.get("default").and_then(Value::as_i64).map_or([255; 3], argb),
    }
}

fn flat_icon(textures: &TextureRegistry, layers: &[(u16, [u8; 3])], size: u32) -> Image {
    let base = layers.iter().map(|(l, _)| textures.texture(*l).image.width).max().unwrap_or(16);
    let mut out = Image::new(base, base);
    for &(layer, tint) in layers {
        let img = resize(&textures.texture(layer).image, base);
        for (dst, src) in out.pixels.as_chunks_mut::<4>().0.iter_mut().zip(img.pixels.as_chunks::<4>().0) {
            let mut px = [src[0], src[1], src[2], src[3]];
            tint_pixel(&mut px, tint);
            if px[3] >= 128 || dst[3] == 0 {
                dst.copy_from_slice(&px);
            }
        }
    }
    resize(&out, size)
}

fn mul(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2])
}

fn rot(axis: usize, deg: f32) -> [[f32; 3]; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    match axis {
        0 => [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]],
        1 => [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]],
        _ => [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
    }
}

/// Software rasterizer: orthographic view through the GUI transform
/// (`rotationXYZ`, then scale; +Y up, +Z towards the viewer), z-buffered,
/// alpha-tested, 2× supersampled.
fn render_3d(quads: &[IconQuad], t: Transform, size: u32) -> Image {
    let n = size * SS;
    let k = n as f32 / 16.0;
    let (rx, ry, rz) = (rot(0, t.rotation[0]), rot(1, t.rotation[1]), rot(2, t.rotation[2]));
    let transform = |p: [f32; 3]| {
        let v = [(p[0] - 8.0) * t.scale[0], (p[1] - 8.0) * t.scale[1], (p[2] - 8.0) * t.scale[2]];
        let v = mul(&rx, mul(&ry, mul(&rz, v)));
        [n as f32 / 2.0 + (v[0] + t.translation[0]) * k, n as f32 / 2.0 - (v[1] + t.translation[1]) * k, v[2]]
    };
    let mut color = vec![[0u8; 4]; (n * n) as usize];
    let mut depth = vec![f32::MIN; (n * n) as usize];
    for q in quads {
        let s = q.positions.map(transform);
        // Screen-space winding: front faces are clockwise once Y is flipped.
        let area = (s[1][0] - s[0][0]) * (s[2][1] - s[0][1]) - (s[2][0] - s[0][0]) * (s[1][1] - s[0][1]);
        if area >= 0.0 {
            continue;
        }
        let normal = {
            let a = q.positions;
            let e1 = [a[1][0] - a[0][0], a[1][1] - a[0][1], a[1][2] - a[0][2]];
            let e2 = [a[2][0] - a[1][0], a[2][1] - a[1][1], a[2][2] - a[1][2]];
            let c = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
            mul(&rx, mul(&ry, mul(&rz, c)))
        };
        let light = if !q.shade || normal[1] > normal[0].abs().max(normal[2].abs()) {
            1.0
        } else if normal[1] < -normal[0].abs().max(normal[2].abs()) {
            0.5
        } else if normal[0] < 0.0 {
            0.8
        } else {
            0.6
        };
        for tri in [[0, 1, 2], [0, 2, 3]] {
            raster_triangle(&tri.map(|i| s[i]), &tri.map(|i| q.uvs[i]), q, light, n, &mut color, &mut depth);
        }
    }
    // Box-filter downsample with premultiplied alpha.
    let mut out = Image::new(size, size);
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0u32; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    let c = color[((y * SS + sy) * n + x * SS + sx) as usize];
                    let a = u32::from(c[3]);
                    for ch in 0..3 {
                        acc[ch] += u32::from(c[ch]) * a;
                    }
                    acc[3] += a;
                }
            }
            let d = ((y * size + x) * 4) as usize;
            if let Some(total) = std::num::NonZeroU32::new(acc[3]) {
                for ch in 0..3 {
                    out.pixels[d + ch] = (acc[ch] / total) as u8;
                }
                out.pixels[d + 3] = (acc[3] / (SS * SS)) as u8;
            }
        }
    }
    out
}

fn raster_triangle(
    s: &[[f32; 3]; 3],
    uv: &[[f32; 2]; 3],
    q: &IconQuad,
    light: f32,
    n: u32,
    color: &mut [[u8; 4]],
    depth: &mut [f32],
) {
    let min_x = s.iter().map(|p| p[0]).fold(f32::MAX, f32::min).floor().max(0.0) as u32;
    let max_x = s.iter().map(|p| p[0]).fold(f32::MIN, f32::max).ceil().min(n as f32) as u32;
    let min_y = s.iter().map(|p| p[1]).fold(f32::MAX, f32::min).floor().max(0.0) as u32;
    let max_y = s.iter().map(|p| p[1]).fold(f32::MIN, f32::max).ceil().min(n as f32) as u32;
    let edge = |a: [f32; 3], b: [f32; 3], px: f32, py: f32| (b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0]);
    let area = edge(s[0], s[1], s[2][0], s[2][1]);
    if area.abs() < 1e-6 {
        return;
    }
    let tex = q.texture;
    for y in min_y..max_y {
        for x in min_x..max_x {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = edge(s[1], s[2], px, py) / area;
            let w1 = edge(s[2], s[0], px, py) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                continue;
            }
            let z = w0 * s[0][2] + w1 * s[1][2] + w2 * s[2][2];
            let i = (y * n + x) as usize;
            if z < depth[i] - 1e-3 {
                continue;
            }
            let u = w0 * uv[0][0] + w1 * uv[1][0] + w2 * uv[2][0];
            let v = w0 * uv[0][1] + w1 * uv[1][1] + w2 * uv[2][1];
            let tx = ((u / 16.0 * tex.width as f32) as i64).clamp(0, tex.width as i64 - 1) as u32;
            let ty = ((v / 16.0 * tex.height as f32) as i64).clamp(0, tex.height as i64 - 1) as u32;
            let o = ((ty * tex.width + tx) * 4) as usize;
            let mut px = [tex.pixels[o], tex.pixels[o + 1], tex.pixels[o + 2], tex.pixels[o + 3]];
            if px[3] == 0 {
                continue;
            }
            tint_pixel(&mut px, q.tint);
            for c in &mut px[..3] {
                *c = (f32::from(*c) * light) as u8;
            }
            if px[3] == 255 {
                color[i] = px;
                depth[i] = z;
            } else {
                // Translucent texel: blend over what is behind, keep depth.
                let a = f32::from(px[3]) / 255.0;
                let dst = color[i];
                let da = f32::from(dst[3]) / 255.0;
                let out_a = a + da * (1.0 - a);
                for c in 0..3 {
                    color[i][c] = ((f32::from(px[c]) * a + f32::from(dst[c]) * da * (1.0 - a)) / out_a.max(1e-6)) as u8;
                }
                color[i][3] = (out_a * 255.0) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::test_support::{pack, png};

    #[test]
    fn flat_and_block_icons() {
        let p = pack(&[
            ("minecraft/items/stick.json", br#"{"model":{"type":"minecraft:model","model":"minecraft:item/stick"}}"#),
            ("minecraft/models/item/stick.json", br#"{"parent":"minecraft:item/generated","textures":{"layer0":"minecraft:item/stick"}}"#),
            ("minecraft/models/item/generated.json", br#"{"parent":"builtin/generated"}"#),
            ("minecraft/textures/item/stick.png", &png([150, 100, 50, 255])),
            ("minecraft/items/stone.json", br#"{"model":{"type":"minecraft:model","model":"minecraft:block/stone"}}"#),
            (
                "minecraft/models/block/stone.json",
                br##"{"textures":{"all":"block/stone"},"elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{
                "up":{"texture":"#all"},"north":{"texture":"#all"},"east":{"texture":"#all"},"south":{"texture":"#all"},"west":{"texture":"#all"},"down":{"texture":"#all"}}}]}"##,
            ),
            ("minecraft/textures/block/stone.png", &png([100, 100, 100, 255])),
        ]);
        let stick = item_icon(&p, "stick", 32).unwrap();
        assert_eq!((stick.width, &stick.pixels[..4]), (32, &[150, 100, 50, 255][..]));
        let stone = item_icon(&p, "minecraft:stone", 32).unwrap();
        let px = |x: u32, y: u32| &stone.pixels[((y * 32 + x) * 4) as usize..((y * 32 + x) * 4 + 4) as usize];
        assert_eq!(px(0, 0)[3], 0, "transparent corner");
        assert_eq!(px(16, 4), &[100, 100, 100, 255], "top face is fully lit");
        assert!(px(8, 20)[0] > px(24, 20)[0], "left face is brighter than right face");
        assert!(item_icon(&p, "nothing", 32).is_none());
    }
}
