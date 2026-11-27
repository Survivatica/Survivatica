//! wgpu renderer for meshed schematics.
//!
//! Performance design:
//! * cube faces are 8-byte packed quads expanded in the vertex shader (vertex
//!   pulling from a storage buffer); other geometry uses 16-byte vertices;
//! * block textures live in one mipmapped texture array, tints in a small table;
//! * chunk meshes live in a few large buffer "pages" ([`pool`]): one bind per
//!   page, then one small draw per chunk and face group;
//! * per-chunk frustum culling, plus skipping face groups that point away from
//!   the camera (about half of all faces);
//! * shared quad index buffer, reverse-Z infinite depth, offscreen 4x MSAA
//!   target composited into the host UI.

mod camera;
mod frustum;
mod lines;
mod pipelines;
pub mod pool;
mod renderer;
mod scene;
mod textures;

pub use camera::{Camera, CameraController, CameraInput, NavMode};
pub use frustum::Frustum;
pub use lines::{LineVertex, Lines};
pub use renderer::{FrameParams, FrameStats, RenderSettings, Renderer};
pub use scene::{Scene, SceneStats};

/// Device limits the renderer benefits from, given what the adapter supports:
/// more texture-array layers (one per block texture) than the WebGPU default of 256.
pub fn preferred_limits(adapter: &wgpu::Limits) -> wgpu::Limits {
    wgpu::Limits {
        max_texture_array_layers: adapter.max_texture_array_layers.min(2048),
        max_texture_dimension_2d: 8192.min(adapter.max_texture_dimension_2d),
        ..wgpu::Limits::default()
    }
}
