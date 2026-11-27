struct Globals {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    fog_color: vec4<f32>,
    params: vec4<f32>,
};
@group(0) @binding(0) var<uniform> g: Globals;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: VsOut;
    out.ndc = uv * 2.0 - 1.0;
    out.clip = vec4<f32>(out.ndc, 0.0, 1.0);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Ray direction from the inverse view-projection (reverse-Z: far plane at 0).
    let far = g.inv_view_proj * vec4<f32>(in.ndc, 0.0001, 1.0);
    let dir = normalize(far.xyz / far.w - g.camera_pos.xyz);
    let horizon = g.fog_color.rgb;
    let zenith = vec3<f32>(0.012, 0.018, 0.035);
    let ground = horizon * 0.55;
    let t = dir.y;
    let sky = select(mix(horizon, ground, clamp(-t * 3.0, 0.0, 1.0)), mix(horizon, zenith, pow(clamp(t, 0.0, 1.0), 0.6)), t > 0.0);
    return vec4<f32>(sky, 1.0);
}
