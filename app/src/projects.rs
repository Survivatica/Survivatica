//! Survival projects, without the interface: what identifies a schematic
//! (an id stamped in its metadata, or a hash of its blocks), its preview
//! image and colour, and creating a project from a structure.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use litestudio_schematic::nbt::Tag;
use litestudio_schematic::{Litematic, Structure};
use litestudio_store::{Project, Status};
use sha2::{Digest, Sha256};

/// Key of the project id in a schematic's metadata (kept by Litematica).
pub const METADATA_KEY: &str = "SurvivaticaProject";

/// Side of the preview image, in pixels.
pub const PREVIEW_SIZE: usize = 256;

/// Hash of the blocks, wherever the schematic sits: the same build under
/// another name or in another folder gives the same fingerprint.
pub fn fingerprint(s: &Structure) -> String {
    let keys: Vec<String> = s.palette.iter().map(ToString::to_string).collect();
    let min = s.content_bounds().map_or(glam::IVec3::ZERO, |b| b.min);
    let mut order: Vec<u32> = (0..s.positions.len() as u32).collect();
    order.sort_unstable_by_key(|&i| {
        let p = s.positions[i as usize];
        (p.y, p.z, p.x)
    });
    let mut h = Sha256::new();
    for i in order {
        let p = s.positions[i as usize] - min;
        h.update(p.x.to_le_bytes());
        h.update(p.y.to_le_bytes());
        h.update(p.z.to_le_bytes());
        h.update(keys[s.states[i as usize] as usize].as_bytes());
        h.update([0]);
    }
    h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// The project id stamped in a schematic, if any.
pub fn stamped_id(s: &Structure) -> Option<String> {
    s.metadata.extra.get(METADATA_KEY).and_then(Tag::as_str).map(str::to_owned)
}

/// What a schematic file is, to recognise it in a Litematica placement.
#[derive(Debug, Clone)]
pub struct Identity {
    pub project: Option<String>,
    pub fingerprint: String,
    pub name: String,
}

pub fn identify(path: &Path) -> Result<(Identity, Arc<Structure>), String> {
    let lit = Litematic::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let s = Structure::from_litematic(&lit).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = if lit.metadata.name.is_empty() {
        path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    } else {
        lit.metadata.name.clone()
    };
    Ok((Identity { project: stamped_id(&s), fingerprint: fingerprint(&s), name }, Arc::new(s)))
}

// ------------------------------------------------------------------ preview

/// An isometric picture of the build (RGBA, `PREVIEW_SIZE` square, transparent
/// background), every block drawn as a small shaded cube with its colour.
pub fn render_preview(s: &Structure, colors: &[[u8; 3]]) -> Vec<u8> {
    let n = PREVIEW_SIZE;
    let mut rgba = vec![0u8; n * n * 4];
    let Some(b) = s.content_bounds() else { return rgba };
    // A block corner (x, y, z) goes to u = x - z, v = (x + z) / 2 - y; its
    // cube covers u ± 1, v ± 1 around it.
    let (max_x, max_y, max_z) = (b.max.x - 1, b.max.y - 1, b.max.z - 1);
    let (u0, u1) = ((b.min.x - max_z) as f32 - 1.0, (max_x - b.min.z) as f32 + 1.0);
    let v0 = (b.min.x + b.min.z) as f32 / 2.0 - max_y as f32 - 1.0;
    let v1 = (max_x + max_z) as f32 / 2.0 - b.min.y as f32 + 1.0;
    let margin = 8.0;
    let room = n as f32 - 2.0 * margin;
    let scale = (room / (u1 - u0)).min(room / (v1 - v0)).min(48.0);
    let ox = margin + (room - (u1 - u0) * scale) / 2.0 - u0 * scale;
    let oy = margin + (room - (v1 - v0) * scale) / 2.0 - v0 * scale;

    // Which face each pixel of a cube shows: 1 top, 2 x side, 3 z side.
    let side = ((2.0 * scale).ceil() as usize).max(1);
    let sprite: Vec<u8> = (0..side * side)
        .map(|k| {
            if side == 1 {
                return 1;
            }
            let (i, j) = (k % side, k / side);
            let u = (i as f32 + 0.5) / scale - 1.0;
            let v = (j as f32 + 0.5) / scale - 1.0;
            if u.abs() > 1.0 || v < -1.0 + u.abs() / 2.0 || v > 1.0 - u.abs() / 2.0 {
                0
            } else if u.abs() / 2.0 + (v + 0.5).abs() <= 0.5 {
                1
            } else if u >= 0.0 {
                2
            } else {
                3
            }
        })
        .collect();
    let shade = [0.0, 1.0, 0.78, 0.62];
    let mut depth = vec![i32::MIN; n * n];
    for (&p, &st) in s.positions.iter().zip(&s.states) {
        let c = colors.get(st as usize).copied().unwrap_or([180, 180, 180]);
        let d = p.x + p.y + p.z;
        let u = (p.x - p.z) as f32;
        let v = (p.x + p.z) as f32 / 2.0 - p.y as f32;
        let left = (ox + u * scale - scale).round() as i32;
        let top = (oy + v * scale - scale).round() as i32;
        for (k, &face) in sprite.iter().enumerate() {
            if face == 0 {
                continue;
            }
            let (x, y) = (left + (k % side) as i32, top + (k / side) as i32);
            if x < 0 || y < 0 || x >= n as i32 || y >= n as i32 {
                continue;
            }
            let at = y as usize * n + x as usize;
            if depth[at] > d {
                continue;
            }
            depth[at] = d;
            let f = shade[face as usize];
            let px = &mut rgba[at * 4..at * 4 + 4];
            for ch in 0..3 {
                px[ch] = (c[ch] as f32 * f) as u8;
            }
            px[3] = 255;
        }
    }
    rgba
}

/// A soft background colour that goes with a preview: its average hue,
/// darkened and moderately saturated (the interface is dark).
pub fn auto_color(rgba: &[u8]) -> [u8; 3] {
    let (mut sum, mut n) = ([0f64; 3], 0f64);
    for px in rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 0) {
        for ch in 0..3 {
            sum[ch] += f64::from(px[ch]);
        }
        n += 1.0;
    }
    if n == 0.0 {
        return [0x2a, 0x3a, 0x4a];
    }
    let avg = sum.map(|v| (v / n / 255.0) as f32);
    let (h, s, _) = rgb_to_hsl(avg);
    hsl_to_rgb(h, s.clamp(0.22, 0.5), 0.26)
}

fn rgb_to_hsl([r, g, b]: [f32; 3]) -> (f32, f32, f32) {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if max == min {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |mut t: f32| {
        t = t.rem_euclid(1.0);
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };
    [f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0)]
}

pub fn write_png(path: &Path, rgba: &[u8], size: usize) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), size as u32, size as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(rgba).map_err(|e| e.to_string())
}

pub fn read_png(path: &Path) -> Option<(Vec<u8>, [usize; 2])> {
    let file = std::fs::File::open(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    (info.color_type == png::ColorType::Rgba).then_some((buf, [info.width as usize, info.height as usize]))
}

// ------------------------------------------------------------------ create

/// Everything needed to start a project (gathered on the UI thread).
pub struct NewProject {
    pub id: String,
    pub name: String,
    pub structure: Arc<Structure>,
    pub region_names: Vec<String>,
    /// Colour of each palette entry, for the preview.
    pub colors: Vec<[u8; 3]>,
    /// The saved work and step it comes from.
    pub work: Option<(String, u32)>,
    /// The file placed (or to be placed) in the world.
    pub schematic_path: Option<PathBuf>,
    pub target_path: PathBuf,
    pub preview_path: PathBuf,
}

/// Write the project's files (its own copy of the schematic, stamped with
/// its id, and the preview) and describe it. Runs in the background.
pub fn prepare(p: NewProject) -> Result<Project, String> {
    if let Some(dir) = p.target_path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    crate::document::write_litematic_stamped(&p.structure, &p.region_names, p.target_path.clone(), false, Some(&p.id))?;
    let preview = render_preview(&p.structure, &p.colors);
    write_png(&p.preview_path, &preview, PREVIEW_SIZE)?;
    let size = p.structure.content_bounds().map_or([0; 3], |b| b.size().to_array());
    Ok(Project {
        id: p.id,
        name: p.name,
        status: Status::Planned,
        color: Some(auto_color(&preview)),
        color_auto: true,
        work_id: p.work.as_ref().map(|w| w.0.clone()),
        work_seq: p.work.map(|w| w.1),
        schematic_path: p.schematic_path,
        fingerprint: fingerprint(&p.structure),
        total_blocks: p.structure.block_count() as u64,
        size,
        created_at: litestudio_store::now_ms(),
        started_at: None,
        finished_at: None,
        built: 0,
        last_reading_at: None,
        notes: String::new(),
    })
}

/// Colour of each palette entry: textures when loaded, flat colours otherwise.
pub fn palette_colors(s: &Structure, packs: Option<&litestudio_assets::ResourcePacks>) -> Vec<[u8; 3]> {
    let baked = match packs {
        Some(p) => litestudio_assets::bake_palette(p, &s.palette),
        None => litestudio_mesh::appearance::flat_palette(&s.palette),
    };
    (0..s.palette.len() as u32).map(|i| baked.get(i).color).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::IVec3;
    use litestudio_schematic::{BlockBox, BlockState, Metadata};

    fn cube(offset: IVec3) -> Structure {
        let mut positions = Vec::new();
        for y in 0..3 {
            for z in 0..3 {
                for x in 0..3 {
                    positions.push(offset + IVec3::new(x, y, z));
                }
            }
        }
        Structure {
            palette: vec![BlockState::air(), BlockState::simple("minecraft:stone")],
            states: vec![1; positions.len()],
            positions,
            source_boxes: vec![BlockBox::new(offset, offset + IVec3::splat(3))],
            tile_entities: Vec::new(),
            entities: Vec::new(),
            block_ticks: Vec::new(),
            fluid_ticks: Vec::new(),
            version: 7,
            sub_version: None,
            data_version: 3953,
            metadata: Metadata::default(),
        }
    }

    #[test]
    fn fingerprint_ignores_where_the_build_is() {
        let a = cube(IVec3::ZERO);
        let b = cube(IVec3::new(100, -20, 7));
        assert_eq!(fingerprint(&a), fingerprint(&b));
        let mut c = cube(IVec3::ZERO);
        c.states[5] = 0;
        c.palette.push(BlockState::simple("minecraft:dirt"));
        c.states[5] = 2;
        assert_ne!(fingerprint(&a), fingerprint(&c));
    }

    #[test]
    fn preview_draws_the_three_faces() {
        let s = cube(IVec3::ZERO);
        let colors = vec![[0, 0, 0], [200, 100, 50]];
        let img = render_preview(&s, &colors);
        let opaque: Vec<&[u8; 4]> = img.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).collect();
        assert!(opaque.len() > PREVIEW_SIZE * PREVIEW_SIZE / 10, "the cube fills a good part of the image");
        // Top, and the two sides darker.
        for f in [1.0, 0.78, 0.62] {
            let r = (200.0 * f) as u8;
            assert!(opaque.iter().any(|p| p[0] == r), "face shaded {f}");
        }
        let c = auto_color(&img);
        assert!(c[0] > c[2], "orange-ish build, orange-ish background");
        assert!(c.iter().all(|&v| v < 140), "dark background");
    }

    #[test]
    fn stamped_files_are_recognised() {
        let dir = std::env::temp_dir().join(format!("survivatica-proj-{}", litestudio_store::new_id()));
        let s = Arc::new(cube(IVec3::ZERO));
        let p = prepare(NewProject {
            id: "abc".into(),
            name: "Cube".into(),
            structure: s.clone(),
            region_names: vec!["main".into()],
            colors: vec![[0; 3], [90, 90, 90]],
            work: Some(("w".into(), 3)),
            schematic_path: None,
            target_path: dir.join("target.litematic"),
            preview_path: dir.join("preview.png"),
        })
        .unwrap();
        assert_eq!((p.total_blocks, p.size, p.work_seq), (27, [3, 3, 3], Some(3)));
        let (id, _) = identify(&dir.join("target.litematic")).unwrap();
        assert_eq!(id.project.as_deref(), Some("abc"));
        assert_eq!(id.fingerprint, p.fingerprint);
        let (png, size) = read_png(&dir.join("preview.png")).unwrap();
        assert_eq!((png.len(), size), (PREVIEW_SIZE * PREVIEW_SIZE * 4, [PREVIEW_SIZE, PREVIEW_SIZE]));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod preview_snapshot {
    /// cargo test -p litestudio preview_of_samples -- --ignored
    #[test]
    #[ignore = "writes images to target/ for review"]
    fn preview_of_samples() {
        let out = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/ui-snapshots");
        std::fs::create_dir_all(&out).unwrap();
        for name in ["Pyramid Temple", "Elevator"] {
            let path =
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../samples/{name}.litematic"));
            let Ok((_, s)) = super::identify(&path) else { continue };
            let colors = super::palette_colors(&s, None);
            let img = super::render_preview(&s, &colors);
            let c = super::auto_color(&img);
            // Composited on its background colour, as on the card.
            let mut bg = Vec::with_capacity(img.len());
            for px in img.as_chunks::<4>().0 {
                let a = f32::from(px[3]) / 255.0;
                for ch in 0..3 {
                    bg.push((f32::from(px[ch]) * a + f32::from(c[ch]) * (1.0 - a)) as u8);
                }
                bg.push(255);
            }
            super::write_png(&out.join(format!("preview-{name}.png")), &bg, super::PREVIEW_SIZE).unwrap();
        }
    }
}
