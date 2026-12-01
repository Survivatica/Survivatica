//! Texture loading (PNG, first animation frame) and the registry that builds
//! the texture array layers of a baked palette.

use std::collections::HashMap;
use std::io::Cursor;

use litestudio_mesh::model::{Image, TextureSet};

use crate::id;
use crate::packs::ResourcePacks;

/// Largest layer size used for the texture array (bigger packs are downscaled).
const MAX_LAYER_SIZE: u32 = 64;

/// A decoded texture (first frame) with what the baker needs to know about it.
#[derive(Debug, Clone)]
pub struct Texture {
    pub image: Image,
    /// Some texel is fully transparent.
    pub has_transparent: bool,
    /// Fraction of texels with partial alpha (1..=254).
    pub partial_fraction: f32,
    /// Average colour of non-transparent texels.
    pub average: [u8; 3],
}

impl Texture {
    pub fn from_image(image: Image) -> Self {
        let mut transparent = false;
        let mut partial = 0usize;
        let mut sum = [0u64; 3];
        let mut n = 0u64;
        for px in image.pixels.as_chunks::<4>().0 {
            match px[3] {
                0 => transparent = true,
                255 => {}
                _ => partial += 1,
            }
            if px[3] > 0 {
                for c in 0..3 {
                    sum[c] += u64::from(px[c]);
                }
                n += 1;
            }
        }
        let texels = (image.width * image.height).max(1) as f32;
        let average = if n == 0 { [0; 3] } else { sum.map(|s| (s / n) as u8) };
        Self { image, has_transparent: transparent, partial_fraction: partial as f32 / texels, average }
    }
}

/// Widest texture decoded (packs go up to 512 or 1024 px).
const MAX_PNG_WIDTH: u32 = 4096;
/// Tallest texture decoded: animated strips stack their frames vertically.
const MAX_PNG_HEIGHT: u32 = 32768;
/// Largest decoded image, in bytes.
const MAX_PNG_BYTES: usize = 64 << 20;

/// Whether an image of this size may be decoded (the header is checked
/// before allocating: a 100-byte PNG can claim 60000 × 60000 pixels).
fn png_size_ok(width: u32, height: u32) -> bool {
    width <= MAX_PNG_WIDTH && height <= MAX_PNG_HEIGHT && (width as usize * height as usize * 4) <= MAX_PNG_BYTES
}

/// Decode a PNG to RGBA8 (palette, grey and 16-bit images are converted).
/// Images too large for a texture give None.
pub fn decode_png(bytes: &[u8]) -> Option<Image> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = (reader.info().width, reader.info().height);
    if !png_size_ok(width, height) {
        log::warn!("PNG of {width} × {height} pixels is too large, ignored");
        return None;
    }
    let size = reader.output_buffer_size()?;
    if size > MAX_PNG_BYTES {
        return None;
    }
    let mut buf = vec![0; size];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let data = &buf[..info.buffer_size()];
    let pixels: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => {
            data.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect()
        }
        png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None, // expanded by normalize_to_color8
    };
    Some(Image { width: w, height: h, pixels })
}

/// First square frame of an animated strip (taller than wide).
fn first_frame(img: Image) -> Image {
    if img.height <= img.width {
        return img;
    }
    let size = img.width;
    Image { width: size, height: size, pixels: img.pixels[..(size * size * 4) as usize].to_vec() }
}

/// Nearest-neighbour resize.
pub fn resize(img: &Image, size: u32) -> Image {
    if img.width == size && img.height == size {
        return img.clone();
    }
    let mut out = Image::new(size, size);
    for y in 0..size {
        for x in 0..size {
            let sx = (x * img.width / size).min(img.width - 1);
            let sy = (y * img.height / size).min(img.height - 1);
            let s = ((sy * img.width + sx) * 4) as usize;
            let d = ((y * size + x) * 4) as usize;
            out.pixels[d..d + 4].copy_from_slice(&img.pixels[s..s + 4]);
        }
    }
    out
}

/// Load a texture by id (`minecraft:block/stone`).
pub fn load(packs: &ResourcePacks, texture_id: &str) -> Option<Texture> {
    let bytes = packs.read(&id::asset_path("textures", texture_id, "png"))?;
    let img = decode_png(&bytes)?;
    if img.width == 0 || img.height == 0 {
        return None;
    }
    Some(Texture::from_image(first_frame(img)))
}

/// Multiply RGB by a tint (sRGB × sRGB / 255, like vanilla vertex colours).
pub fn tint_pixel(px: &mut [u8], tint: [u8; 3]) {
    for c in 0..3 {
        px[c] = ((u16::from(px[c]) * u16::from(tint[c])) / 255) as u8;
    }
}

/// Textures referenced by a palette, deduplicated, in layer order.
#[derive(Default)]
pub struct TextureRegistry {
    index: HashMap<String, u16>,
    textures: Vec<Texture>,
    names: Vec<String>,
    missing: HashMap<String, ()>,
}

impl TextureRegistry {
    /// Layer of a texture, loading it on first use. None if it does not exist.
    pub fn get(&mut self, packs: &ResourcePacks, texture_id: &str) -> Option<u16> {
        if let Some(&i) = self.index.get(texture_id) {
            return Some(i);
        }
        if self.missing.contains_key(texture_id) {
            return None;
        }
        match load(packs, texture_id) {
            Some(t) => Some(self.insert(texture_id.to_owned(), t)),
            None => {
                log::debug!("missing texture {texture_id}");
                self.missing.insert(texture_id.to_owned(), ());
                None
            }
        }
    }

    /// Register an already-built texture under a synthetic name.
    pub fn insert(&mut self, name: String, texture: Texture) -> u16 {
        if let Some(&i) = self.index.get(&name) {
            return i;
        }
        let i = self.textures.len() as u16;
        self.index.insert(name.clone(), i);
        self.textures.push(texture);
        self.names.push(name);
        i
    }

    /// The plain white layer used by flat-colour fallbacks (colour comes from the tint).
    pub fn white(&mut self) -> u16 {
        self.insert("litestudio:white".into(), Texture::from_image(Image::solid(16, [255; 4])))
    }

    pub fn texture(&self, layer: u16) -> &Texture {
        &self.textures[layer as usize]
    }

    pub fn name(&self, layer: u16) -> &str {
        &self.names[layer as usize]
    }

    /// Build the texture array: every layer resized to the largest used size (≤ 64).
    pub fn finish(self) -> TextureSet {
        let size = self.textures.iter().map(|t| t.image.width).max().unwrap_or(16).clamp(1, MAX_LAYER_SIZE);
        TextureSet { size, layers: self.textures.iter().map(|t| resize(&t.image, size)).collect(), names: self.names }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::test_support::{pack, png};

    #[test]
    fn loads_and_analyses_png() {
        let p = pack(&[
            ("minecraft/textures/block/a.png", &png([10, 20, 30, 255])),
            ("minecraft/textures/block/b.png", &png([0, 0, 0, 0])),
        ]);
        let a = load(&p, "minecraft:block/a").unwrap();
        assert_eq!((a.image.width, a.average, a.has_transparent), (16, [10, 20, 30], false));
        assert!(load(&p, "minecraft:block/b").unwrap().has_transparent);
        let mut reg = TextureRegistry::default();
        assert_eq!(reg.get(&p, "minecraft:block/a"), Some(0));
        assert_eq!(reg.get(&p, "minecraft:block/a"), Some(0));
        assert_eq!(reg.get(&p, "minecraft:block/zzz"), None);
        assert_eq!(reg.white(), 1);
        let set = reg.finish();
        assert_eq!((set.size, set.layers.len()), (16, 2));
    }

    #[test]
    fn huge_png_headers_are_refused_before_allocating() {
        assert!(png_size_ok(16, 16));
        assert!(png_size_ok(512, 512 * 32), "high-resolution animated strip");
        assert!(!png_size_ok(60000, 60000));
        assert!(!png_size_ok(4096, 32768), "512 MiB once decoded");
        // Signature and IHDR only, claiming 60000 × 60000 pixels.
        let mut header = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut header, 60000, 60000);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let w = enc.write_header().unwrap();
            drop(w);
        }
        assert!(header.len() < 100);
        assert!(decode_png(&header).is_none());
        assert!(decode_png(&png([1, 2, 3, 255])).is_some());
    }

    #[test]
    fn animated_strips_keep_the_first_frame_and_resize_is_nearest() {
        let mut strip = Image::new(2, 4);
        strip.pixels[..8].copy_from_slice(&[1, 1, 1, 255, 2, 2, 2, 255]);
        let f = first_frame(strip);
        assert_eq!((f.width, f.height), (2, 2));
        let big = resize(&f, 4);
        assert_eq!(&big.pixels[..4], &[1, 1, 1, 255]);
        assert_eq!(&big.pixels[8..12], &[2, 2, 2, 255]);
    }
}
