//! Render pipelines and bind group layouts.

use crate::lines::LineVertex;
use crate::renderer::{COLOR_FORMAT, DEPTH_FORMAT, MSAA};

pub(crate) struct Pipelines {
    pub scene_layout: wgpu::BindGroupLayout,
    pub quads_layout: wgpu::BindGroupLayout,
    pub composite_layout: wgpu::BindGroupLayout,
    pub sky: wgpu::RenderPipeline,
    pub grid_opaque: wgpu::RenderPipeline,
    pub grid_translucent: wgpu::RenderPipeline,
    pub model_opaque: wgpu::RenderPipeline,
    pub model_translucent: wgpu::RenderPipeline,
    pub lines: wgpu::RenderPipeline,
    pub composite: wgpu::RenderPipeline,
}

fn entry(binding: u32, visibility: wgpu::ShaderStages, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None }
}

const STORAGE: wgpu::BindingType = wgpu::BindingType::Buffer {
    ty: wgpu::BufferBindingType::Storage { read_only: true },
    has_dynamic_offset: false,
    min_binding_size: None,
};

fn texture(dim: wgpu::TextureViewDimension) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: dim,
        multisampled: false,
    }
}

impl Pipelines {
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        use wgpu::ShaderStages as S;
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("litestudio scene layout"),
            entries: &[
                entry(0, S::VERTEX_FRAGMENT, uniform),
                entry(1, S::VERTEX, STORAGE),
                entry(2, S::FRAGMENT, texture(wgpu::TextureViewDimension::D2Array)),
                entry(3, S::FRAGMENT, sampler),
                entry(4, S::FRAGMENT, STORAGE),
            ],
        });
        let quads_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("litestudio grid quads layout"),
            entries: &[entry(0, S::VERTEX, STORAGE)],
        });
        let composite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("litestudio composite layout"),
            entries: &[entry(0, S::FRAGMENT, texture(wgpu::TextureViewDimension::D2)), entry(1, S::FRAGMENT, sampler)],
        });
        let layout = |label, groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let scene_pl = layout("litestudio scene", &[Some(&scene_layout)]);
        let grid_pl = layout("litestudio grid", &[Some(&scene_layout), Some(&quads_layout)]);
        let composite_pl = layout("litestudio composite", &[Some(&composite_layout)]);

        let shader = |name: &str, src: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(name),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            })
        };
        let voxel = shader("voxel.wgsl", include_str!("shaders/voxel.wgsl"));
        let sky_sh = shader("sky.wgsl", include_str!("shaders/sky.wgsl"));
        let lines_sh = shader("lines.wgsl", include_str!("shaders/lines.wgsl"));
        let comp_sh = shader("composite.wgsl", include_str!("shaders/composite.wgsl"));

        let msaa = wgpu::MultisampleState { count: MSAA, mask: !0, alpha_to_coverage_enabled: false };
        let premultiplied = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let depth = |write: bool, compare| {
            Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(write),
                depth_compare: Some(compare),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            })
        };
        // Reverse-Z: nearer is greater.
        let test = wgpu::CompareFunction::GreaterEqual;
        let model_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<litestudio_mesh::ModelVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Uint16x4, 1 => Uint16x2, 2 => Uint32],
        })];
        let voxel_pipeline = |label: &str,
                              pl: &wgpu::PipelineLayout,
                              vs: &str,
                              buffers: &[Option<wgpu::VertexBufferLayout>],
                              translucent: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(pl),
                vertex: wgpu::VertexState {
                    module: &voxel,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                // Translucent faces are visible from both sides (looking through glass/water).
                primitive: wgpu::PrimitiveState {
                    cull_mode: if translucent { None } else { Some(wgpu::Face::Back) },
                    ..Default::default()
                },
                depth_stencil: depth(!translucent, test),
                multisample: msaa,
                fragment: Some(wgpu::FragmentState {
                    module: &voxel,
                    entry_point: Some(if translucent { "fs_translucent" } else { "fs_opaque" }),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR_FORMAT,
                        blend: if translucent { premultiplied } else { None },
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let grid_opaque = voxel_pipeline("litestudio grid opaque", &grid_pl, "vs_grid", &[], false);
        let grid_translucent = voxel_pipeline("litestudio grid translucent", &grid_pl, "vs_grid", &[], true);
        let model_opaque = voxel_pipeline("litestudio model opaque", &scene_pl, "vs_model", &model_buffers, false);
        let model_translucent =
            voxel_pipeline("litestudio model translucent", &scene_pl, "vs_model", &model_buffers, true);

        let sky = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("litestudio sky"),
            layout: Some(&scene_pl),
            vertex: wgpu::VertexState {
                module: &sky_sh,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: depth(false, wgpu::CompareFunction::Always),
            multisample: msaa,
            fragment: Some(wgpu::FragmentState {
                module: &sky_sh,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(COLOR_FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let lines = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("litestudio lines"),
            layout: Some(&scene_pl),
            vertex: wgpu::VertexState {
                module: &lines_sh,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<LineVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
                })],
            },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::LineList, ..Default::default() },
            depth_stencil: depth(false, test),
            multisample: msaa,
            fragment: Some(wgpu::FragmentState {
                module: &lines_sh,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR_FORMAT,
                    blend: premultiplied,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let composite = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("litestudio composite"),
            layout: Some(&composite_pl),
            vertex: wgpu::VertexState {
                module: &comp_sh,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &comp_sh,
                entry_point: Some(if target_format.is_srgb() { "fs_to_linear_target" } else { "fs_to_gamma_target" }),
                compilation_options: Default::default(),
                targets: &[Some(target_format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            scene_layout,
            quads_layout,
            composite_layout,
            sky,
            grid_opaque,
            grid_translucent,
            model_opaque,
            model_translucent,
            lines,
            composite,
        }
    }
}
