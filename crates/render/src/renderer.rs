//! Frame rendering: sky, opaque geometry (cube faces, then models), translucent
//! geometry and line overlays into an offscreen 4x MSAA target, then a
//! composite pass into the host's render pass (egui's, in the app).

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, UVec2, Vec3};
use litestudio_mesh::FACE_GROUPS;
use litestudio_mesh::model::BakedPalette;
use wgpu::util::DeviceExt;

use crate::camera::Camera;
use crate::frustum::Frustum;
use crate::lines::Lines;
use crate::pipelines::Pipelines;
use crate::scene::{GpuChunk, Scene};
use crate::textures::{self, GpuTextures};

pub(crate) const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub(crate) const MSAA: u32 = 4;

/// User-tunable look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderSettings {
    /// 0 = no ambient occlusion, 1 = full.
    pub ambient_occlusion: f32,
    /// Exponential fog density per block (0 = off). See [`RenderSettings::fog_for_size`].
    pub fog_density: f32,
    /// Horizon / fog colour, linear RGB.
    pub horizon: [f32; 3],
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self { ambient_occlusion: 1.0, fog_density: 0.0, horizon: [0.13, 0.17, 0.24] }
    }
}

impl RenderSettings {
    /// A fog density that only softens the far side of a build of this diagonal.
    pub fn fog_for_size(diagonal: f32) -> f32 {
        0.25 / diagonal.max(32.0)
    }
}

/// Everything needed to render one frame.
#[derive(Debug, Clone, Copy)]
pub struct FrameParams {
    pub camera: Camera,
    /// Viewport size in physical pixels.
    pub size: UVec2,
    pub settings: RenderSettings,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub visible_chunks: u32,
    pub drawn_quads: u64,
    pub draw_calls: u32,
    pub texture_layers: u32,
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    fog: [f32; 4],
    params: [f32; 4],
}

struct Targets {
    size: UVec2,
    msaa_color: wgpu::TextureView,
    depth: wgpu::TextureView,
    resolve: wgpu::TextureView,
    composite_bind_group: wgpu::BindGroup,
}

/// The four geometry passes, in drawing order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pass {
    GridOpaque,
    ModelOpaque,
    GridTranslucent,
    ModelTranslucent,
}

impl Pass {
    fn is_grid(self) -> bool {
        matches!(self, Pass::GridOpaque | Pass::GridTranslucent)
    }
}

/// One draw: a quad range in a pool page, for a chunk slot.
#[derive(Clone, Copy)]
struct Draw {
    base_vertex: u32,
    quads: u32,
    slot: u32,
}

/// Consecutive draws sharing a pass and a page (one pipeline/buffer bind).
#[derive(Clone, Copy)]
struct Run {
    pass: Pass,
    page: u32,
    first: u32,
    count: u32,
}

pub struct Renderer {
    pub scene: Scene,
    lines: Lines,
    lines_dirty: bool,
    pipelines: Pipelines,
    globals: wgpu::Buffer,
    sampler: wgpu::Sampler,
    composite_sampler: wgpu::Sampler,
    textures: Option<GpuTextures>,
    /// Rebuilt when the textures or the origins buffer change.
    scene_bind_group: Option<wgpu::BindGroup>,
    /// One bind group per grid page.
    quad_bind_groups: Vec<wgpu::BindGroup>,
    targets: Option<Targets>,
    index_buffer: Option<(wgpu::Buffer, u32)>,
    origins_buffer: Option<(wgpu::Buffer, usize)>,
    line_buffer: Option<(wgpu::Buffer, u32)>,
    runs: Vec<Run>,
    draws: Vec<Draw>,
    stats: FrameStats,
}

impl Renderer {
    /// `target_format`: format of the pass `paint` will draw into.
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("litestudio globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Crisp texels up close, trilinear minification far away.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("litestudio blocks"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let composite_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("litestudio composite"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            scene: Scene::default(),
            lines: Lines::default(),
            lines_dirty: false,
            pipelines: Pipelines::new(device, target_format),
            globals,
            sampler,
            composite_sampler,
            textures: None,
            scene_bind_group: None,
            quad_bind_groups: Vec::new(),
            targets: None,
            index_buffer: None,
            origins_buffer: None,
            line_buffer: None,
            runs: Vec::new(),
            draws: Vec::new(),
            stats: FrameStats::default(),
        }
    }

    /// Upload the textures and tints of a palette. Call before drawing its meshes.
    pub fn set_palette(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, palette: &BakedPalette) {
        self.textures = Some(textures::upload(device, queue, &palette.textures, &palette.tints));
        self.scene_bind_group = None;
    }

    /// Drop all chunk meshes (and their GPU pages).
    pub fn clear_scene(&mut self) {
        self.scene.clear();
        self.quad_bind_groups.clear();
    }

    pub fn set_lines(&mut self, lines: Lines) {
        self.lines = lines;
        self.lines_dirty = true;
    }

    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, size: UVec2) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let tex = |label: &str, format, samples, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let msaa_color = tex("litestudio msaa color", COLOR_FORMAT, MSAA, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let depth = tex("litestudio depth", DEPTH_FORMAT, MSAA, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let resolve = tex(
            "litestudio resolve",
            COLOR_FORMAT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let composite_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("litestudio composite"),
            layout: &self.pipelines.composite_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&resolve) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.composite_sampler) },
            ],
        });
        self.targets = Some(Targets { size, msaa_color, depth, resolve, composite_bind_group });
    }

    fn ensure_buffers(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if self.textures.is_none() {
            // No palette yet: a single white layer keeps the pipeline valid.
            let empty = litestudio_mesh::model::TextureSet { size: 1, ..Default::default() };
            self.textures = Some(textures::upload(device, queue, &empty, &[[255; 3]]));
        }
        // Shared quad index pattern 0,1,2, 0,2,3 for up to `max_quads` quads.
        let needed = self.scene.max_quads.max(1);
        if self.index_buffer.as_ref().is_none_or(|(_, q)| *q < needed) {
            let quads = needed.next_power_of_two();
            let indices: Vec<u32> = (0..quads).flat_map(|q| [0, 1, 2, 0, 2, 3].map(|i| q * 4 + i)).collect();
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("litestudio quad indices"),
                contents: bytemuck::cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            });
            self.index_buffer = Some((buffer, quads));
        }
        if self.scene.origins_dirty || self.origins_buffer.is_none() {
            let n = self.scene.origins.len().max(1);
            if self.origins_buffer.as_ref().is_none_or(|(_, cap)| *cap < n) {
                let cap = n.next_power_of_two();
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("litestudio chunk origins"),
                    size: (cap * 16) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.origins_buffer = Some((buffer, cap));
                self.scene_bind_group = None;
            }
            if !self.scene.origins.is_empty() {
                let buffer = &self.origins_buffer.as_ref().expect("created above").0;
                queue.write_buffer(buffer, 0, bytemuck::cast_slice(&self.scene.origins));
            }
            self.scene.origins_dirty = false;
        }
        if self.scene_bind_group.is_none() {
            let t = self.textures.as_ref().expect("ensured above");
            let origins = &self.origins_buffer.as_ref().expect("ensured above").0;
            self.scene_bind_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("litestudio scene"),
                layout: &self.pipelines.scene_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.globals.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: origins.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&t.view) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 4, resource: t.tints.as_entire_binding() },
                ],
            }));
        }
        while self.quad_bind_groups.len() < self.scene.grid.page_count() {
            let page = self.quad_bind_groups.len() as u32;
            self.quad_bind_groups.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("litestudio grid page"),
                layout: &self.pipelines.quads_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.scene.grid.page_buffer(page).as_entire_binding(),
                }],
            }));
        }
        if self.lines_dirty {
            self.line_buffer = (!self.lines.vertices.is_empty()).then(|| {
                let b = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("litestudio lines"),
                    contents: bytemuck::cast_slice(&self.lines.vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                (b, self.lines.vertices.len() as u32)
            });
            self.lines_dirty = false;
        }
    }

    /// Cull and sort chunks, producing draw runs grouped by pass and pool page.
    fn build_draw_lists(&mut self, camera: &Camera, view_proj: Mat4) {
        let frustum = Frustum::from_view_proj(view_proj);
        let eye = camera.eye;
        let mut visible: Vec<(f32, &GpuChunk)> = self
            .scene
            .chunks
            .values()
            .filter(|c| frustum.intersects_aabb(c.min, c.max))
            .map(|c| (((c.min + c.max) * 0.5 - eye).length_squared(), c))
            .collect();
        visible.sort_by(|a, b| a.0.total_cmp(&b.0)); // front to back

        self.draws.clear();
        self.runs.clear();
        let mut quads = 0u64;
        let mut add = |runs: &mut Vec<Run>, draws: &mut Vec<Draw>, pass: Pass, page: u32, draw: Draw| {
            quads += u64::from(draw.quads);
            match runs.last_mut() {
                Some(r) if r.pass == pass && r.page == page => r.count += 1,
                _ => runs.push(Run { pass, page, first: draws.len() as u32, count: 1 }),
            }
            draws.push(draw);
        };

        // Opaque passes: per page, only the face groups that can face the camera.
        for pass in [Pass::GridOpaque, Pass::ModelOpaque] {
            let mut by_page: Vec<Vec<Draw>> = Vec::new();
            for (_, c) in &visible {
                let (alloc, groups, per_quad) = match pass {
                    Pass::GridOpaque => (c.grid, &c.grid_groups, 1),
                    _ => (c.model, &c.model_groups, 4),
                };
                let Some(a) = alloc else { continue };
                let facing = face_group_visibility(eye, c.min, c.max);
                let mut g = 0;
                while g < FACE_GROUPS {
                    if !facing[g] {
                        g += 1;
                        continue;
                    }
                    let start = g;
                    while g < FACE_GROUPS && facing[g] {
                        g += 1;
                    }
                    let (q0, q1) = (groups[start], groups[g]);
                    if q1 > q0 {
                        let page = a.page as usize;
                        if by_page.len() <= page {
                            by_page.resize_with(page + 1, Vec::new);
                        }
                        // Grid allocations count quads, model allocations count vertices.
                        let base_vertex = (a.offset / per_quad + q0) * 4;
                        by_page[page].push(Draw { base_vertex, quads: q1 - q0, slot: c.slot });
                    }
                }
            }
            for (page, draws) in by_page.into_iter().enumerate() {
                for d in draws {
                    add(&mut self.runs, &mut self.draws, pass, page as u32, d);
                }
            }
        }
        // Translucent passes: back to front.
        for pass in [Pass::GridTranslucent, Pass::ModelTranslucent] {
            for (_, c) in visible.iter().rev() {
                let (alloc, per_quad) = match pass {
                    Pass::GridTranslucent => (c.grid_translucent, 1),
                    _ => (c.model_translucent, 4),
                };
                if let Some(a) = alloc {
                    let draw = Draw { base_vertex: a.offset / per_quad * 4, quads: a.len / per_quad, slot: c.slot };
                    add(&mut self.runs, &mut self.draws, pass, a.page, draw);
                }
            }
        }
        self.stats = FrameStats {
            visible_chunks: visible.len() as u32,
            drawn_quads: quads,
            draw_calls: self.draws.len() as u32,
            texture_layers: self.textures.as_ref().map_or(0, |t| t.layers),
        };
    }

    /// Render the scene into the offscreen target. Call once per frame before `paint`.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame: &FrameParams,
    ) {
        let size = frame.size.max(UVec2::ONE);
        // Huge viewports render at the device's largest texture size and are
        // stretched by `paint`; the aspect ratio stays the viewport's.
        self.ensure_targets(device, target_size(size, device.limits().max_texture_dimension_2d));
        self.ensure_buffers(device, queue);
        let aspect = size.x as f32 / size.y as f32;
        let view_proj = frame.camera.view_proj(aspect);
        let s = frame.settings;
        let globals = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            camera_pos: frame.camera.eye.extend(1.0).to_array(),
            fog: [s.horizon[0], s.horizon[1], s.horizon[2], s.fog_density],
            params: [s.ambient_occlusion, 0.0, 0.0, 0.0],
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        self.build_draw_lists(&frame.camera, view_proj);

        let t = self.targets.as_ref().expect("ensured");
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("litestudio scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &t.msaa_color,
                depth_slice: None,
                resolve_target: Some(&t.resolve),
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Discard },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &t.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, self.scene_bind_group.as_ref().expect("ensured"), &[]);
        pass.set_pipeline(&self.pipelines.sky);
        pass.draw(0..3, 0..1);

        if let Some((indices, _)) = &self.index_buffer {
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            let mut current: Option<Pass> = None;
            for run in &self.runs {
                if current != Some(run.pass) {
                    pass.set_pipeline(match run.pass {
                        Pass::GridOpaque => &self.pipelines.grid_opaque,
                        Pass::ModelOpaque => &self.pipelines.model_opaque,
                        Pass::GridTranslucent => &self.pipelines.grid_translucent,
                        Pass::ModelTranslucent => &self.pipelines.model_translucent,
                    });
                    current = Some(run.pass);
                }
                if run.pass.is_grid() {
                    pass.set_bind_group(1, &self.quad_bind_groups[run.page as usize], &[]);
                } else {
                    pass.set_vertex_buffer(0, self.scene.model.page_buffer(run.page).slice(..));
                }
                // Direct draws: measured as fast as multi-draw-indirect here (GPU-bound),
                // and multi-draw-indirect gave non-deterministic results on Mesa/Intel.
                for d in &self.draws[run.first as usize..(run.first + run.count) as usize] {
                    pass.draw_indexed(0..d.quads * 6, d.base_vertex as i32, d.slot..d.slot + 1);
                }
            }
        }
        if let Some((lines, n)) = &self.line_buffer {
            pass.set_pipeline(&self.pipelines.lines);
            pass.set_vertex_buffer(0, lines.slice(..));
            pass.draw(0..*n, 0..1);
        }
    }

    /// Draw the rendered image into the host pass (viewport already set to the widget rect).
    pub fn paint(&self, pass: &mut wgpu::RenderPass<'static>) {
        if let Some(t) = &self.targets {
            pass.set_pipeline(&self.pipelines.composite);
            pass.set_bind_group(0, &t.composite_bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

/// Offscreen target size for a viewport of `size`, each side clamped to
/// `1..=max_dim` (larger textures fail wgpu validation).
fn target_size(size: UVec2, max_dim: u32) -> UVec2 {
    size.clamp(UVec2::ONE, UVec2::splat(max_dim.max(1)))
}

/// Which face groups of a chunk can be seen from `eye` (see `litestudio_mesh::model::Dir`).
fn face_group_visibility(eye: Vec3, min: Vec3, max: Vec3) -> [bool; FACE_GROUPS] {
    [eye.x > min.x, eye.x < max.x, eye.y > min.y, eye.y < max.y, eye.z > min.z, eye.z < max.z, true]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_pointing_away_are_skipped() {
        let v = face_group_visibility(Vec3::new(100.0, 5.0, 5.0), Vec3::ZERO, Vec3::splat(32.0));
        assert_eq!(v, [true, false, true, true, true, true, true]);
        let inside = face_group_visibility(Vec3::splat(16.0), Vec3::ZERO, Vec3::splat(32.0));
        assert!(inside.iter().all(|&b| b));
    }

    #[test]
    fn targets_fit_the_device() {
        assert_eq!(target_size(UVec2::new(1920, 1080), 8192), UVec2::new(1920, 1080));
        assert_eq!(target_size(UVec2::new(20000, 300), 8192), UVec2::new(8192, 300));
        assert_eq!(target_size(UVec2::ZERO, 8192), UVec2::ONE);
        assert_eq!(target_size(UVec2::new(5, 5), 0), UVec2::ONE);
    }
}
