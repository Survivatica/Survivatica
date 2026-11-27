// Copies the resolved 3D view into egui's render pass (inside the callback rect).
@group(0) @binding(0) var color_tex: texture_2d<f32>;
@group(0) @binding(1) var color_sampler: sampler;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: VsOut;
    out.clip = vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
    out.uv = vec2<f32>(uv.x, 1.0 - uv.y);
    return out;
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3(0.0031308));
}

// The texture is sRGB, so sampling returns linear values.
@fragment
fn fs_to_linear_target(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSample(color_tex, color_sampler, in.uv).rgb, 1.0);
}

@fragment
fn fs_to_gamma_target(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(linear_to_srgb(textureSample(color_tex, color_sampler, in.uv).rgb), 1.0);
}
