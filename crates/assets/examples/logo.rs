//! Survivatica logo: an isometric 3×3×3 cube, half built (grass and dirt),
//! half still a blueprint (Litematica-like ghost blocks). One geometry,
//! written as SVG (README, GitHub) and rasterised to PNG and ICO (app and
//! executable icons).
//!
//! `cargo run --release -p litestudio-assets --example logo -- branding`

use std::path::Path;

/// Logo canvas, in SVG units.
const SIZE: f32 = 512.0;

#[derive(Clone, Copy)]
struct Rgba([f32; 4]);

impl Rgba {
    const fn hex(rgb: u32, a: f32) -> Self {
        Self([((rgb >> 16) & 0xff) as f32 / 255.0, ((rgb >> 8) & 0xff) as f32 / 255.0, (rgb & 0xff) as f32 / 255.0, a])
    }

    fn shade(self, k: f32) -> Self {
        Self([self.0[0] * k, self.0[1] * k, self.0[2] * k, self.0[3]])
    }

    fn svg(self) -> String {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", c(self.0[0]), c(self.0[1]), c(self.0[2]))
    }
}

const BACKGROUND: Rgba = Rgba::hex(0x151a22, 1.0);
const BORDER: Rgba = Rgba::hex(0x2c3340, 1.0);
const GRASS: Rgba = Rgba::hex(0x4ade80, 1.0);
const DIRT: Rgba = Rgba::hex(0x9a6538, 1.0);
const GHOST_FILL: Rgba = Rgba::hex(0x60a5fa, 0.16);
const GHOST_LINE: Rgba = Rgba::hex(0x7cc0ff, 1.0);

/// One shape of the drawing, in draw order.
enum Shape {
    Polygon(Vec<[f32; 2]>, Rgba),
    /// Closed outline of this width.
    Outline(Vec<[f32; 2]>, Rgba, f32),
    RoundedRect {
        inset: f32,
        radius: f32,
        fill: Rgba,
        stroke: Rgba,
        width: f32,
    },
}

/// Is the voxel built (else a blueprint ghost)? A staircase going down
/// from the left face to the right one: the build in progress.
fn built(x: i32, y: i32, z: i32) -> bool {
    y <= z - x + 1
}

fn shapes() -> Vec<Shape> {
    let n = 3;
    let unit = 62.0_f32;
    let (a, b, h) = (unit * 0.866, unit * 0.5, unit);
    let nf = n as f32;
    // Silhouette from the top corner (0, n, 0) to the bottom one (n, 0, n):
    // centre it vertically.
    let height = 2.0 * nf * b + nf * h;
    let top_y = (SIZE - height) / 2.0;
    let p = |x: f32, y: f32, z: f32| -> [f32; 2] { [SIZE / 2.0 + (x - z) * a, top_y + (x + z) * b + (nf - y) * h] };

    let mut out = vec![Shape::RoundedRect { inset: 8.0, radius: 104.0, fill: BACKGROUND, stroke: BORDER, width: 6.0 }];
    let mut voxels: Vec<(i32, i32, i32)> =
        (0..n).flat_map(|x| (0..n).flat_map(move |y| (0..n).map(move |z| (x, y, z)))).collect();
    // Painter's order for this view (from +x, +y, +z).
    voxels.sort_by_key(|&(x, y, z)| (x + y + z, y));
    let mut ghosts = Vec::new();
    for (x, y, z) in voxels {
        let (fx, fy, fz) = (x as f32, y as f32, z as f32);
        let top = vec![
            p(fx, fy + 1.0, fz),
            p(fx + 1.0, fy + 1.0, fz),
            p(fx + 1.0, fy + 1.0, fz + 1.0),
            p(fx, fy + 1.0, fz + 1.0),
        ];
        let left = vec![
            p(fx, fy, fz + 1.0),
            p(fx + 1.0, fy, fz + 1.0),
            p(fx + 1.0, fy + 1.0, fz + 1.0),
            p(fx, fy + 1.0, fz + 1.0),
        ];
        let right = vec![
            p(fx + 1.0, fy, fz),
            p(fx + 1.0, fy, fz + 1.0),
            p(fx + 1.0, fy + 1.0, fz + 1.0),
            p(fx + 1.0, fy + 1.0, fz),
        ];
        if built(x, y, z) {
            let covered = y + 1 < n && built(x, y + 1, z);
            out.push(Shape::Polygon(top, if covered { DIRT } else { GRASS }));
            out.push(Shape::Polygon(left.clone(), DIRT.shade(0.82)));
            out.push(Shape::Polygon(right.clone(), DIRT.shade(0.62)));
            if !covered {
                // Grass fringe on the sides, like a grass block.
                let band = 0.24;
                let fringe = |face: &Vec<[f32; 2]>| {
                    let lerp = |p: [f32; 2], q: [f32; 2], t: f32| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
                    vec![lerp(face[3], face[0], band), lerp(face[2], face[1], band), face[2], face[3]]
                };
                out.push(Shape::Polygon(fringe(&left), GRASS.shade(0.8)));
                out.push(Shape::Polygon(fringe(&right), GRASS.shade(0.62)));
            }
        } else {
            // Only the faces on the cube's surface: a glass blueprint grid.
            for (face, exposed) in [(top, y + 1 == n), (left, z + 1 == n), (right, x + 1 == n)] {
                if exposed {
                    out.push(Shape::Polygon(face.clone(), GHOST_FILL));
                    ghosts.push(face);
                }
            }
        }
    }
    // Blueprint lines on top of everything, like Litematica's overlay.
    for face in ghosts {
        out.push(Shape::Outline(face, GHOST_LINE, 4.0));
    }
    out
}

fn write_svg(path: &Path, shapes: &[Shape]) {
    let pts = |v: &[[f32; 2]]| v.iter().map(|p| format!("{:.1},{:.1}", p[0], p[1])).collect::<Vec<_>>().join(" ");
    let mut s = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {SIZE} {SIZE}\" width=\"{SIZE}\" height=\"{SIZE}\">\n"
    );
    s.push_str("  <title>Survivatica</title>\n");
    for shape in shapes {
        match shape {
            Shape::Polygon(v, c) => {
                s.push_str(&format!("  <polygon points=\"{}\" fill=\"{}\"", pts(v), c.svg()));
                if c.0[3] < 1.0 {
                    s.push_str(&format!(" fill-opacity=\"{:.2}\"", c.0[3]));
                }
                s.push_str("/>\n");
            }
            Shape::Outline(v, c, w) => s.push_str(&format!(
                "  <polygon points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{w}\" stroke-linejoin=\"round\"/>\n",
                pts(v),
                c.svg()
            )),
            Shape::RoundedRect { inset, radius, fill, stroke, width } => s.push_str(&format!(
                "  <rect x=\"{inset}\" y=\"{inset}\" width=\"{w}\" height=\"{w}\" rx=\"{radius}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{width}\"/>\n",
                fill.svg(),
                stroke.svg(),
                w = SIZE - 2.0 * inset
            )),
        }
    }
    s.push_str("</svg>\n");
    std::fs::write(path, s).expect("writing the SVG");
}

/// Straight-alpha RGBA image, `side` × `side`.
struct Canvas {
    side: usize,
    px: Vec<[f32; 4]>,
}

impl Canvas {
    fn blend(&mut self, i: usize, c: Rgba, coverage: f32) {
        let a = c.0[3] * coverage;
        if a <= 0.0 {
            return;
        }
        let d = &mut self.px[i];
        let out_a = a + d[3] * (1.0 - a);
        for k in 0..3 {
            d[k] = (c.0[k] * a + d[k] * d[3] * (1.0 - a)) / out_a.max(1e-6);
        }
        d[3] = out_a;
    }

    /// Coverage of each pixel by `inside`, with 4×4 supersampling.
    fn fill(&mut self, c: Rgba, bbox: [f32; 4], inside: impl Fn(f32, f32) -> bool) {
        let scale = self.side as f32 / SIZE;
        let (x0, y0) = (((bbox[0] * scale).floor().max(0.0)) as usize, ((bbox[1] * scale).floor().max(0.0)) as usize);
        let (x1, y1) =
            (((bbox[2] * scale).ceil() as usize).min(self.side), ((bbox[3] * scale).ceil() as usize).min(self.side));
        const S: usize = 4;
        for py in y0..y1 {
            for px in x0..x1 {
                let mut hits = 0;
                for sy in 0..S {
                    for sx in 0..S {
                        let x = (px as f32 + (sx as f32 + 0.5) / S as f32) / scale;
                        let y = (py as f32 + (sy as f32 + 0.5) / S as f32) / scale;
                        hits += usize::from(inside(x, y));
                    }
                }
                self.blend(py * self.side + px, c, hits as f32 / (S * S) as f32);
            }
        }
    }
}

fn in_polygon(v: &[[f32; 2]], x: f32, y: f32) -> bool {
    let mut inside = false;
    let mut j = v.len() - 1;
    for i in 0..v.len() {
        let (a, b) = (v[i], v[j]);
        if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((p[0] - a[0] - t * dx).powi(2) + (p[1] - a[1] - t * dy).powi(2)).sqrt()
}

fn bbox(v: &[[f32; 2]], pad: f32) -> [f32; 4] {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for p in v {
        b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
    }
    [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad]
}

fn rounded_rect_inside(x: f32, y: f32, inset: f32, radius: f32) -> bool {
    let (lo, hi) = (inset + radius, SIZE - inset - radius);
    let cx = x.clamp(lo, hi);
    let cy = y.clamp(lo, hi);
    (x - cx).powi(2) + (y - cy).powi(2) <= radius * radius
        && x >= inset
        && x <= SIZE - inset
        && y >= inset
        && y <= SIZE - inset
}

fn render(shapes: &[Shape], side: usize) -> Vec<u8> {
    let mut c = Canvas { side, px: vec![[0.0; 4]; side * side] };
    // Thin strokes stay visible on small icons.
    let min_width = SIZE / side as f32 * 1.1;
    for shape in shapes {
        match shape {
            Shape::Polygon(v, col) => c.fill(*col, bbox(v, 1.0), |x, y| in_polygon(v, x, y)),
            Shape::Outline(v, col, w) => {
                let w = w.max(min_width);
                c.fill(*col, bbox(v, w), |x, y| {
                    (0..v.len()).any(|i| segment_distance([x, y], v[i], v[(i + 1) % v.len()]) <= w / 2.0)
                })
            }
            Shape::RoundedRect { inset, radius, fill, stroke, width } => {
                let full = [0.0, 0.0, SIZE, SIZE];
                c.fill(*stroke, full, |x, y| rounded_rect_inside(x, y, *inset - width / 2.0, *radius + width / 2.0));
                c.fill(*fill, full, |x, y| rounded_rect_inside(x, y, *inset + width / 2.0, *radius - width / 2.0));
            }
        }
    }
    c.px.iter().flat_map(|p| p.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect()
}

fn encode_png(rgba: &[u8], side: usize) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, side as u32, side as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().expect("png header").write_image_data(rgba).expect("png data");
    }
    out
}

/// A Windows icon holding PNG images (supported since Vista).
fn encode_ico(images: &[(usize, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0, 0, 1, 0];
    out.extend((images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (side, data) in images {
        let s = if *side >= 256 { 0 } else { *side as u8 };
        out.extend([s, s, 0, 0]);
        out.extend(1u16.to_le_bytes());
        out.extend(32u16.to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend((offset as u32).to_le_bytes());
        offset += data.len();
    }
    for (_, data) in images {
        out.extend(data);
    }
    out
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "branding".into());
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).expect("output directory");
    let shapes = shapes();
    write_svg(&dir.join("survivatica.svg"), &shapes);
    let mut ico = Vec::new();
    for side in [16, 24, 32, 48, 64, 128, 256, 512] {
        let png = encode_png(&render(&shapes, side), side);
        if side <= 256 {
            ico.push((side, png.clone()));
        }
        if matches!(side, 32 | 64 | 128 | 256 | 512) {
            std::fs::write(dir.join(format!("survivatica-{side}.png")), &png).expect("writing a PNG");
        }
    }
    std::fs::write(dir.join("survivatica.ico"), encode_ico(&ico)).expect("writing the ICO");
    println!("logo written to {}", dir.display());
}
