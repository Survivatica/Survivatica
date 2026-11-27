//! Block/item model JSON: parsing, parent resolution, and turning elements
//! into quads (element rotation, model rotation, uvlock), following vanilla's
//! `FaceBakery` conventions.

use std::collections::HashMap;
use std::sync::Arc;

use litestudio_mesh::model::Dir;
use serde_json::Value;

use crate::id;
use crate::packs::ResourcePacks;

/// Element rotation (`rotation` of an element).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ElementRotation {
    pub origin: [f32; 3],
    pub axis: usize,
    pub angle: f32,
    pub rescale: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    pub uv: Option<[f32; 4]>,
    /// Texture reference (`#name` or a resource id).
    pub texture: String,
    pub cullface: Option<Dir>,
    /// Quarter turns (face `rotation` / 90).
    pub rotation: u8,
    pub tintindex: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub rotation: Option<ElementRotation>,
    pub shade: bool,
    pub faces: Vec<(Dir, Face)>,
}

/// `display.gui` transform.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub rotation: [f32; 3],
    pub translation: [f32; 3],
    pub scale: [f32; 3],
}

impl Transform {
    /// Vanilla `block/block` GUI transform.
    pub const BLOCK_GUI: Transform =
        Transform { rotation: [30.0, 225.0, 0.0], translation: [0.0; 3], scale: [0.625; 3] };
}

#[derive(Debug, Clone, Default)]
struct RawModel {
    parent: Option<String>,
    textures: Vec<(String, String)>,
    elements: Option<Vec<Element>>,
    gui: Option<Transform>,
}

/// A model with its parent chain flattened.
#[derive(Debug, Clone, Default)]
pub struct ResolvedModel {
    pub elements: Vec<Element>,
    /// Texture variables, child definitions override parents.
    pub textures: HashMap<String, String>,
    pub gui: Option<Transform>,
    /// True if the chain ends at `builtin/generated` (flat item sprite).
    pub generated: bool,
}

impl ResolvedModel {
    /// Follow `#var` references to a texture id.
    pub fn texture(&self, reference: &str) -> Option<String> {
        let mut r = reference;
        for _ in 0..16 {
            match r.strip_prefix('#') {
                Some(var) => r = self.textures.get(var)?,
                None => return Some(id::normalize(r)),
            }
        }
        None
    }
}

fn f32x3(v: Option<&Value>) -> Option<[f32; 3]> {
    let a = v?.as_array()?;
    Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32, a.get(2)?.as_f64()? as f32])
}

fn parse_element(v: &Value) -> Option<Element> {
    let from = f32x3(v.get("from"))?;
    let to = f32x3(v.get("to"))?;
    let rotation = v.get("rotation").and_then(|r| {
        let axis = match r.get("axis")?.as_str()? {
            "x" => 0,
            "y" => 1,
            "z" => 2,
            _ => return None,
        };
        Some(ElementRotation {
            origin: f32x3(r.get("origin")).unwrap_or([8.0; 3]),
            axis,
            angle: r.get("angle").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            rescale: r.get("rescale").and_then(Value::as_bool).unwrap_or(false),
        })
    });
    let faces = v
        .get("faces")
        .and_then(Value::as_object)
        .map(|faces| {
            faces
                .iter()
                .filter_map(|(name, f)| {
                    let dir = Dir::from_name(name)?;
                    let uv = f.get("uv").and_then(Value::as_array).and_then(|a| {
                        Some([
                            a.first()?.as_f64()? as f32,
                            a.get(1)?.as_f64()? as f32,
                            a.get(2)?.as_f64()? as f32,
                            a.get(3)?.as_f64()? as f32,
                        ])
                    });
                    Some((
                        dir,
                        Face {
                            uv,
                            texture: f.get("texture")?.as_str()?.to_owned(),
                            cullface: f.get("cullface").and_then(Value::as_str).and_then(Dir::from_name),
                            rotation: ((f.get("rotation").and_then(Value::as_i64).unwrap_or(0).rem_euclid(360) / 90)
                                % 4) as u8,
                            tintindex: f.get("tintindex").and_then(Value::as_i64).unwrap_or(-1) as i32,
                        },
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Element { from, to, rotation, shade: v.get("shade").and_then(Value::as_bool).unwrap_or(true), faces })
}

fn parse_model(v: &Value) -> RawModel {
    let textures = v
        .get("textures")
        .and_then(Value::as_object)
        .map(|t| t.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect())
        .unwrap_or_default();
    let elements =
        v.get("elements").and_then(Value::as_array).map(|els| els.iter().filter_map(parse_element).collect());
    let gui = v.get("display").and_then(|d| d.get("gui")).map(|g| Transform {
        rotation: f32x3(g.get("rotation")).unwrap_or([0.0; 3]),
        translation: f32x3(g.get("translation")).unwrap_or([0.0; 3]),
        scale: f32x3(g.get("scale")).unwrap_or([1.0; 3]),
    });
    RawModel { parent: v.get("parent").and_then(Value::as_str).map(id::normalize), textures, elements, gui }
}

/// Parsed-and-resolved model cache.
pub struct ModelStore<'a> {
    packs: &'a ResourcePacks,
    cache: HashMap<String, Option<Arc<ResolvedModel>>>,
}

impl<'a> ModelStore<'a> {
    pub fn new(packs: &'a ResourcePacks) -> Self {
        Self { packs, cache: HashMap::new() }
    }

    pub fn get(&mut self, model_id: &str) -> Option<Arc<ResolvedModel>> {
        let key = id::normalize(model_id);
        if let Some(m) = self.cache.get(&key) {
            return m.clone();
        }
        let resolved = self.resolve(&key).map(Arc::new);
        self.cache.insert(key, resolved.clone());
        resolved
    }

    fn resolve(&self, key: &str) -> Option<ResolvedModel> {
        let mut chain = Vec::new();
        let mut current = Some(key.to_owned());
        let mut generated = false;
        while let Some(id) = current.take() {
            if chain.len() > 32 {
                log::warn!("model parent chain too deep at {id}");
                break;
            }
            if id == "minecraft:builtin/generated" {
                generated = true;
                break;
            }
            if id.starts_with("minecraft:builtin/") {
                break;
            }
            let Some(json) = self.packs.read_json(&id::asset_path("models", &id, "json")) else {
                if chain.is_empty() {
                    return None;
                }
                log::debug!("missing parent model {id}");
                break;
            };
            let raw = parse_model(&json);
            current = raw.parent.clone();
            chain.push(raw);
        }
        let mut out = ResolvedModel { generated, ..Default::default() };
        // Root first, so children override.
        for raw in chain.into_iter().rev() {
            for (k, v) in raw.textures {
                out.textures.insert(k, v);
            }
            if let Some(els) = raw.elements {
                out.elements = els;
            }
            if raw.gui.is_some() {
                out.gui = raw.gui;
            }
        }
        Some(out)
    }
}

/// A quad produced from a model element, in model units (0..16).
#[derive(Debug, Clone, PartialEq)]
pub struct RawQuad {
    pub positions: [[f32; 3]; 4],
    pub uvs: [[f32; 2]; 4],
    /// Resolved texture id (None if the reference could not be resolved).
    pub texture: Option<String>,
    pub tintindex: i32,
    pub shade: bool,
    pub cullface: Option<Dir>,
    /// Direction the face points to after all rotations (None for rotated elements).
    pub dir: Option<Dir>,
    /// Outward unit normal.
    pub normal: [f32; 3],
}

/// Corners of a face in vanilla `FaceInfo` order (counter-clockwise seen from outside).
fn face_corners(dir: Dir, from: [f32; 3], to: [f32; 3]) -> [[f32; 3]; 4] {
    let ([x0, y0, z0], [x1, y1, z1]) = (from, to);
    match dir {
        Dir::Down => [[x0, y0, z1], [x0, y0, z0], [x1, y0, z0], [x1, y0, z1]],
        Dir::Up => [[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]],
        Dir::North => [[x1, y1, z0], [x1, y0, z0], [x0, y0, z0], [x0, y1, z0]],
        Dir::South => [[x0, y1, z1], [x0, y0, z1], [x1, y0, z1], [x1, y1, z1]],
        Dir::West => [[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]],
        Dir::East => [[x1, y1, z1], [x1, y0, z1], [x1, y0, z0], [x1, y1, z0]],
    }
}

/// Texture coordinate of a position on an axis-aligned face, as vanilla's
/// default UVs map it (also what uvlock keeps).
pub fn world_uv(dir: Dir, p: [f32; 3]) -> [f32; 2] {
    let [x, y, z] = p;
    match dir {
        Dir::Up => [x, z],
        Dir::Down => [x, 16.0 - z],
        Dir::North => [16.0 - x, 16.0 - y],
        Dir::South => [x, 16.0 - y],
        Dir::West => [z, 16.0 - y],
        Dir::East => [16.0 - z, 16.0 - y],
    }
}

/// Vanilla's default `uv` rectangle for a face of an element.
fn default_uv(dir: Dir, from: [f32; 3], to: [f32; 3]) -> [f32; 4] {
    let c = face_corners(dir, from, to);
    let a = world_uv(dir, c[0]);
    let b = world_uv(dir, c[2]);
    [a[0], a[1], b[0], b[1]]
}

/// UVs of the 4 corners: corner i gets base corner (i + rotation) % 4 of
/// `[(u0,v0), (u0,v1), (u1,v1), (u1,v0)]`.
pub fn corner_uvs(uv: [f32; 4], rotation: u8) -> [[f32; 2]; 4] {
    let base = [[uv[0], uv[1]], [uv[0], uv[3]], [uv[2], uv[3]], [uv[2], uv[1]]];
    std::array::from_fn(|i| base[(i + rotation as usize) % 4])
}

fn rotate_axis(p: [f32; 3], axis: usize, degrees: f32) -> [f32; 3] {
    let (s, c) = degrees.to_radians().sin_cos();
    let [x, y, z] = p;
    match axis {
        0 => [x, y * c - z * s, y * s + z * c],
        1 => [x * c + z * s, y, -x * s + z * c],
        _ => [x * c - y * s, x * s + y * c, z],
    }
}

/// Exact rotation by quarter turns (avoids float noise on 90° steps).
fn rotate_quarter(p: [f32; 3], axis: usize, quarter_turns: i32) -> [f32; 3] {
    let mut p = p;
    for _ in 0..quarter_turns.rem_euclid(4) {
        let [x, y, z] = p;
        p = match axis {
            0 => [x, -z, y],
            1 => [z, y, -x],
            _ => [-y, x, z],
        };
    }
    p
}

/// Variant rotation: X then Y, both by the negated angle (vanilla
/// `BlockModelRotation`: `y: 90` turns a north-facing model east).
pub fn rotate_model(p: [f32; 3], x: i32, y: i32) -> [f32; 3] {
    let c = [p[0] - 8.0, p[1] - 8.0, p[2] - 8.0];
    let c = rotate_quarter(c, 0, -x / 90);
    let c = rotate_quarter(c, 1, -y / 90);
    [c[0] + 8.0, c[1] + 8.0, c[2] + 8.0]
}

fn rotate_dir(d: Dir, x: i32, y: i32) -> Dir {
    let n = d.normal().map(|v| v as f32);
    let r = rotate_quarter(rotate_quarter(n, 0, -x / 90), 1, -y / 90);
    let axis = (0..3).max_by(|&a, &b| r[a].abs().total_cmp(&r[b].abs())).unwrap_or(0);
    Dir::from_axis_sign(axis, r[axis] > 0.0)
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn normalize(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l > 1e-6).then(|| [v[0] / l, v[1] / l, v[2] / l])
}

/// Quads of one element under a variant rotation.
pub fn element_quads(el: &Element, model: &ResolvedModel, x: i32, y: i32, uvlock: bool) -> Vec<RawQuad> {
    let mut out = Vec::with_capacity(el.faces.len());
    for (dir, face) in &el.faces {
        let mut positions = face_corners(*dir, el.from, el.to);
        let uv = face.uv.unwrap_or_else(|| default_uv(*dir, el.from, el.to));
        let mut uvs = corner_uvs(uv, face.rotation);

        if let Some(r) = el.rotation
            && r.angle != 0.0
        {
            let scale = if r.rescale { 1.0 / r.angle.to_radians().cos() } else { 1.0 };
            for p in &mut positions {
                let mut v = rotate_axis(sub(*p, r.origin), r.axis, r.angle);
                for (a, c) in v.iter_mut().enumerate() {
                    if a != r.axis {
                        *c *= scale;
                    }
                }
                *p = [v[0] + r.origin[0], v[1] + r.origin[1], v[2] + r.origin[2]];
            }
        }
        if x != 0 || y != 0 {
            for p in &mut positions {
                *p = rotate_model(*p, x, y);
            }
        }
        let Some(normal) = normalize(cross(sub(positions[1], positions[0]), sub(positions[2], positions[1]))) else {
            continue; // degenerate (zero-area) face
        };
        let rotated = el.rotation.is_some_and(|r| r.angle != 0.0);
        let final_dir = (!rotated).then(|| rotate_dir(*dir, x, y));
        if uvlock
            && (x != 0 || y != 0)
            && let Some(d) = final_dir
        {
            uvs = positions.map(|p| world_uv(d, p));
        }
        out.push(RawQuad {
            positions,
            uvs,
            texture: model.texture(&face.texture),
            tintindex: face.tintindex,
            shade: el.shade,
            cullface: face.cullface.map(|c| rotate_dir(c, x, y)),
            dir: final_dir,
            normal,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::test_support::pack;

    fn cube_model() -> ResolvedModel {
        let v = serde_json::json!({
            "textures": {"all": "block/stone"},
            "elements": [{"from": [0,0,0], "to": [16,16,16], "faces": {
                "north": {"texture": "#all", "cullface": "north"},
                "up": {"texture": "#all", "cullface": "up"}
            }}]
        });
        let raw = parse_model(&v);
        ResolvedModel {
            elements: raw.elements.unwrap(),
            textures: raw.textures.into_iter().collect(),
            gui: None,
            generated: false,
        }
    }

    #[test]
    fn parents_and_texture_references_resolve() {
        let p = pack(&[
            ("minecraft/models/block/cube_all.json", br##"{"parent":"block/cube","textures":{"particle":"#all","down":"#all"}}"##),
            ("minecraft/models/block/cube.json", br##"{"parent":"block/block","elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{"down":{"texture":"#down"}}}]}"##),
            ("minecraft/models/block/block.json", br#"{"display":{"gui":{"rotation":[30,225,0],"scale":[0.625,0.625,0.625]}}}"#),
            ("minecraft/models/block/stone.json", br#"{"parent":"minecraft:block/cube_all","textures":{"all":"minecraft:block/stone"}}"#),
        ]);
        let mut store = ModelStore::new(&p);
        let m = store.get("block/stone").unwrap();
        assert_eq!(m.elements.len(), 1);
        assert_eq!(m.texture("#down").as_deref(), Some("minecraft:block/stone"));
        assert_eq!(m.texture("#particle").as_deref(), Some("minecraft:block/stone"));
        assert_eq!(m.gui.unwrap().rotation, [30.0, 225.0, 0.0]);
        assert!(store.get("block/missing").is_none());
    }

    #[test]
    fn default_uvs_match_vanilla() {
        let (from, to) = ([2.0, 3.0, 4.0], [10.0, 11.0, 12.0]);
        assert_eq!(default_uv(Dir::Up, from, to), [2.0, 4.0, 10.0, 12.0]);
        assert_eq!(default_uv(Dir::Down, from, to), [2.0, 4.0, 10.0, 12.0]);
        assert_eq!(default_uv(Dir::North, from, to), [6.0, 5.0, 14.0, 13.0]);
        assert_eq!(default_uv(Dir::South, from, to), [2.0, 5.0, 10.0, 13.0]);
        assert_eq!(default_uv(Dir::West, from, to), [4.0, 5.0, 12.0, 13.0]);
        assert_eq!(default_uv(Dir::East, from, to), [4.0, 5.0, 12.0, 13.0]);
    }

    #[test]
    fn variant_rotation_turns_north_to_east_and_rotates_cullfaces() {
        let m = cube_model();
        let quads = element_quads(&m.elements[0], &m, 0, 90, false);
        let north =
            quads.iter().find(|q| q.texture.is_some() && q.normal[2].abs() < 0.5 && q.normal[1].abs() < 0.5).unwrap();
        assert_eq!(north.dir, Some(Dir::East));
        assert_eq!(north.cullface, Some(Dir::East));
        // x: 90 turns a north face down
        let quads = element_quads(&m.elements[0], &m, 90, 0, false);
        assert!(quads.iter().any(|q| q.dir == Some(Dir::Down) && q.cullface == Some(Dir::Down)));
        // up turns north with x = 90
        assert!(quads.iter().any(|q| q.dir == Some(Dir::North) && q.cullface == Some(Dir::North)));
    }

    #[test]
    fn normals_point_outwards() {
        let m = cube_model();
        for q in element_quads(&m.elements[0], &m, 0, 0, false) {
            let d = q.dir.unwrap().normal().map(|v| v as f32);
            assert_eq!(q.normal, d);
        }
    }

    #[test]
    fn uvlock_keeps_textures_world_aligned() {
        let mut m = cube_model();
        m.elements[0].faces =
            vec![(Dir::Up, Face { uv: None, texture: "#all".into(), cullface: None, rotation: 0, tintindex: -1 })];
        m.elements[0].to = [16.0, 8.0, 8.0]; // half-width slab piece in the north-west quarter
        let q = &element_quads(&m.elements[0], &m, 0, 90, true)[0];
        for (p, uv) in q.positions.iter().zip(&q.uvs) {
            assert_eq!(*uv, [p[0], p[2]], "top face uv follows world x/z");
        }
    }

    #[test]
    fn element_rotation_with_rescale() {
        let mut m = cube_model();
        m.elements[0] = Element {
            from: [0.8, 0.0, 8.0],
            to: [15.2, 16.0, 8.0],
            rotation: Some(ElementRotation { origin: [8.0; 3], axis: 1, angle: 45.0, rescale: true }),
            shade: false,
            faces: vec![(
                Dir::North,
                Face { uv: None, texture: "#all".into(), cullface: None, rotation: 0, tintindex: -1 },
            )],
        };
        let q = &element_quads(&m.elements[0], &m, 0, 0, false)[0];
        assert!(q.dir.is_none());
        // Rescaled diagonal spans (almost) the whole block corner to corner.
        let xs: Vec<f32> = q.positions.iter().map(|p| p[0]).collect();
        let span = xs.iter().cloned().fold(f32::MIN, f32::max) - xs.iter().cloned().fold(f32::MAX, f32::min);
        assert!((span - 14.4).abs() < 0.01, "{span}");
        assert!(!q.shade);
    }
}
