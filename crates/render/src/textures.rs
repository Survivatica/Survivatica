//! Upload of a [`TextureSet`] as a mipmapped 2D texture array, plus tints.

use litestudio_mesh::model::{Image, TextureSet};

pub(crate) struct GpuTextures {
    pub view: wgpu::TextureView,
    pub tints: wgpu::Buffer,
    pub layers: u32,
}

/// Next mip level: 2×2 box filter, colour weighted by alpha so transparent
/// texels do not darken edges.
fn downsample(img: &Image) -> Image {
    let (w, h) = ((img.width / 2).max(1), (img.height / 2).max(1));
    let mut out = Image::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let sx = (x * 2 + dx).min(img.width - 1);
                let sy = (y * 2 + dy).min(img.height - 1);
                let i = ((sy * img.width + sx) * 4) as usize;
                let a = u32::from(img.pixels[i + 3]);
                for c in 0..3 {
                    acc[c] += u32::from(img.pixels[i + c]) * a;
                }
                acc[3] += a;
            }
            let o = ((y * w + x) * 4) as usize;
            for c in 0..3 {
                out.pixels[o + c] = acc[c].checked_div(acc[3]).unwrap_or(0) as u8;
            }
            out.pixels[o + 3] = (acc[3] / 4) as u8;
        }
    }
    out
}

pub(crate) fn upload(device: &wgpu::Device, queue: &wgpu::Queue, set: &TextureSet, tints: &[[u8; 3]]) -> GpuTextures {
    let max_layers = device.limits().max_texture_array_layers as usize;
    let size = set.size.max(1);
    let mut layers: Vec<&Image> = set.layers.iter().take(max_layers).collect();
    if set.layers.len() > max_layers {
        log::warn!(
            "{} textures, device supports {max_layers} array layers; extra textures are dropped",
            set.layers.len()
        );
    }
    let fallback = Image::solid(size, [255, 255, 255, 255]);
    if layers.is_empty() {
        layers.push(&fallback);
    }
    let mip_count = size.ilog2() + 1;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("litestudio block textures"),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: layers.len() as u32 },
        mip_level_count: mip_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (layer, img) in layers.iter().enumerate() {
        assert_eq!((img.width, img.height), (size, size), "all texture layers must share one size");
        let mut level = (*img).clone();
        for mip in 0..mip_count {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: mip,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: layer as u32 },
                    aspect: wgpu::TextureAspect::All,
                },
                &level.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(level.width * 4),
                    rows_per_image: Some(level.height),
                },
                wgpu::Extent3d { width: level.width, height: level.height, depth_or_array_layers: 1 },
            );
            if mip + 1 < mip_count {
                level = downsample(&level);
            }
        }
    }
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let mut packed: Vec<u32> =
        tints.iter().map(|c| u32::from(c[0]) | u32::from(c[1]) << 8 | u32::from(c[2]) << 16 | 0xFF << 24).collect();
    if packed.is_empty() {
        packed.push(u32::MAX);
    }
    let tints = wgpu::util::DeviceExt::create_buffer_init(
        device,
        &wgpu::util::BufferInitDescriptor {
            label: Some("litestudio tints"),
            contents: bytemuck::cast_slice(&packed),
            usage: wgpu::BufferUsages::STORAGE,
        },
    );
    GpuTextures { view, tints, layers: layers.len() as u32 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsample_ignores_transparent_colour() {
        let mut img = Image::new(2, 2);
        img.pixels[..4].copy_from_slice(&[200, 100, 50, 255]);
        // The three other texels are transparent black.
        let m = downsample(&img);
        assert_eq!((m.width, m.height), (1, 1));
        assert_eq!(&m.pixels[..3], &[200, 100, 50]);
        assert_eq!(m.pixels[3], 63);
    }
}
