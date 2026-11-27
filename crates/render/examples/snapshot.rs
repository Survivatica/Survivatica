//! Headless render of a schematic to a PNG, to check the renderer end to end
//! (shaders, pipelines, draws) and measure GPU frame time.
//!
//! cargo run --release -p litestudio-render --example snapshot -- <in.litematic> <out.png> [width height]
//!
//! Set `LITESTUDIO_ASSETS=/path/to/client.jar` to render with real Minecraft textures,
//! `LITESTUDIO_VIEW=zoom,yaw,pitch` (e.g. `0.25,0.4,-0.35`) for a closer camera.

use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use glam::UVec2;
use litestudio_mesh::{ChunkMesh, RenderPalette, VisibilityFilter, VoxelWorld, mesh_chunks};
use litestudio_render::{CameraController, FrameParams, RenderSettings, Renderer};
use litestudio_schematic::{Litematic, Structure};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (input, output) = (&args[1], &args[2]);
    let size =
        UVec2::new(args.get(3).map_or(1280, |v| v.parse().unwrap()), args.get(4).map_or(800, |v| v.parse().unwrap()));

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .expect("no GPU adapter");
    println!("adapter: {:?} ({:?})", adapter.get_info().name, adapter.get_info().backend);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: litestudio_render::preferred_limits(&adapter.limits()),
        ..Default::default()
    }))
    .expect("device");

    let structure = Structure::from_litematic(&Litematic::read(input).expect("read")).expect("structure");
    let world = VoxelWorld::from_structure(&structure);
    let table = match std::env::var_os("LITESTUDIO_ASSETS") {
        Some(jar) => {
            let t = Instant::now();
            let packs = litestudio_assets::ResourcePacks::open(&[jar.into()]).expect("resource packs");
            let baked = litestudio_assets::bake_palette(&packs, &structure.palette);
            println!(
                "baked {} states, {} texture layers in {:.1?}",
                baked.blocks.len(),
                baked.textures.layers.len(),
                t.elapsed()
            );
            RenderPalette::new(&structure.palette, baked)
        }
        None => RenderPalette::flat(&structure.palette),
    };
    let meshes = Mutex::new(Vec::<ChunkMesh>::new());
    let coords: Vec<_> = world.chunk_coords().collect();
    mesh_chunks(&world, &table, &VisibilityFilter::default(), &coords, &AtomicBool::new(false), &|m| {
        meshes.lock().unwrap().push(m)
    });

    let mut renderer = Renderer::new(&device, FORMAT);
    renderer.set_palette(&device, &queue, &table.baked);
    let t = Instant::now();
    for m in meshes.into_inner().unwrap() {
        renderer.scene.insert(&device, &queue, &m);
    }
    println!("upload: {:.1?}  {:?}", t.elapsed(), renderer.scene.stats());

    let mut controller = CameraController::default();
    let b = world.bounds().expect("non-empty");
    controller.frame(b.min.as_vec3(), b.max.as_vec3());
    if let Ok(view) = std::env::var("LITESTUDIO_VIEW") {
        let v: Vec<f32> = view.split(',').filter_map(|x| x.parse().ok()).collect();
        if let [zoom, yaw, pitch] = v[..] {
            controller.distance *= zoom;
            controller.camera.yaw = yaw;
            controller.camera.pitch = pitch;
            controller.update(&litestudio_render::CameraInput::default());
        }
    }
    let diagonal = (b.max - b.min).as_vec3().length();
    let settings = RenderSettings { fog_density: RenderSettings::fog_for_size(diagonal), ..Default::default() };
    let frame = FrameParams { camera: controller.camera, size, settings };

    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("snapshot"),
        size: wgpu::Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());

    // Warm up, then time a few frames.
    let render = |renderer: &mut Renderer| {
        let mut enc = device.create_command_encoder(&Default::default());
        renderer.prepare(&device, &queue, &mut enc, &frame);
        {
            let mut pass = enc
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("composite"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            renderer.paint(&mut pass);
        }
        queue.submit([enc.finish()]);
        device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    };
    render(&mut renderer);
    let n = 20;
    let t = Instant::now();
    for _ in 0..n {
        render(&mut renderer);
    }
    let per_frame = t.elapsed() / n;
    println!("frame: {per_frame:.2?} ({:.0} fps)  {:?}", 1.0 / per_frame.as_secs_f64(), renderer.stats());

    // Read back.
    let row = (size.x * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: u64::from(row * size.y),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(size.y) },
        },
        wgpu::Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = buffer.slice(..).get_mapped_range().expect("mapped range");
    let mut pixels = Vec::with_capacity((size.x * size.y * 4) as usize);
    for y in 0..size.y {
        let start = (y * row) as usize;
        pixels.extend_from_slice(&data[start..start + (size.x * 4) as usize]);
    }
    let file = std::fs::File::create(output).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), size.x, size.y);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&pixels).unwrap();
    println!("wrote {output}");
}
