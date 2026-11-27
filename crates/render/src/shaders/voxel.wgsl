// Textured voxel rendering.
//
// Two geometry paths share the fragment stage:
// * grid quads (8 bytes each, see litestudio_mesh::GridQuad) pulled from a
//   storage buffer: greedy-merged cube faces, texture tiled once per block;
// * model vertices (16 bytes, litestudio_mesh::ModelVertex) for everything else.

struct Globals {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    fog_color: vec4<f32>,   // rgb (linear), density in w
    params: vec4<f32>,      // x: ambient occlusion strength
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> origins: array<vec4<f32>>;
@group(0) @binding(2) var block_textures: texture_2d_array<f32>;
@group(0) @binding(3) var block_sampler: sampler;
@group(0) @binding(4) var<storage, read> tints: array<u32>;

@group(1) @binding(0) var<storage, read> quads: array<vec2<u32>>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    // Grid: block-unit coordinates along the quad's u and v axes. Model: texel uv / 16.
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) params: vec4<u32>, // layer, tint, dir | rot << 3 | kind << 5
    @location(3) light: f32,
};

const KIND_GRID: u32 = 0u;
const KIND_MODEL: u32 = 1u;

// Vanilla diffuse: east/west 0.6, up 1.0, down 0.5, south/north 0.8.
const DIR_SHADE = array<f32, 6>(0.6, 0.6, 1.0, 0.5, 0.8, 0.8);
const CORNERS = array<vec2<f32>, 4>(vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0));
const NEG_ORDER = array<u32, 4>(0u, 3u, 2u, 1u);

fn axis_vec(i: u32) -> vec3<f32> {
    return select(select(vec3(0.0, 0.0, 1.0), vec3(0.0, 1.0, 0.0), i == 1u), vec3(1.0, 0.0, 0.0), i == 0u);
}

@vertex
fn vs_grid(@builtin(vertex_index) vi: u32, @builtin(instance_index) slot: u32) -> VsOut {
    let q = quads[vi / 4u];
    let a = q.x;
    let b = q.y;
    let block = vec3<f32>(f32(a & 31u), f32((a >> 5u) & 31u), f32((a >> 10u) & 31u));
    let dir = (a >> 15u) & 7u;
    let size = vec2<f32>(f32(((a >> 18u) & 31u) + 1u), f32(((a >> 23u) & 31u) + 1u));
    let rot = (a >> 28u) & 3u;
    let shade = (a >> 30u) & 1u;
    let flip = (a >> 31u) & 1u;

    let axis = dir / 2u;
    let positive = (dir % 2u) == 0u;
    let seq = (vi % 4u + flip) % 4u;
    let corner = select(NEG_ORDER[seq], seq, positive);
    let cuv = CORNERS[corner] * size;

    let n = axis_vec(axis);
    let eu = axis_vec((axis + 1u) % 3u);
    let ev = axis_vec((axis + 2u) % 3u);
    let plane = select(0.0, 1.0, positive);
    let world = origins[slot].xyz + block + n * plane + eu * cuv.x + ev * cuv.y;

    let ao = f32((b >> (23u + 2u * corner)) & 3u) / 3.0;
    let ao_factor = mix(1.0, 0.45 + 0.55 * ao, g.params.x);
    let dir_light = select(1.0, DIR_SHADE[dir], shade == 1u);

    var out: VsOut;
    out.clip = g.view_proj * vec4<f32>(world, 1.0);
    out.world = world;
    out.uv = cuv;
    out.params = vec4<u32>(b & 0x7FFu, (b >> 11u) & 0xFFFu, dir | (rot << 3u) | (KIND_GRID << 5u), 0u);
    out.light = dir_light * ao_factor;
    return out;
}

struct ModelIn {
    @location(0) pos_tex: vec4<u32>, // pos.xyz (blocks + 1) * 256, texture layer
    @location(1) uv: vec2<u32>,      // texels * 256
    @location(2) light: u32,         // tint:12 | brightness:8
};

@vertex
fn vs_model(in: ModelIn, @builtin(instance_index) slot: u32) -> VsOut {
    let local = vec3<f32>(in.pos_tex.xyz) / 256.0 - vec3(1.0);
    let world = origins[slot].xyz + local;
    var out: VsOut;
    out.clip = g.view_proj * vec4<f32>(world, 1.0);
    out.world = world;
    out.uv = vec2<f32>(in.uv) / (256.0 * 16.0);
    out.params = vec4<u32>(in.pos_tex.w, in.light & 0xFFFu, KIND_MODEL << 5u, 0u);
    out.light = f32((in.light >> 12u) & 0xFFu) / 255.0;
    return out;
}

// Texture coordinates (0..1) of a cube face, following vanilla's default face
// UVs (side faces upright), then `rot` quarter turns clockwise. `f` holds the
// coordinates along the quad's u and v axes. With `affine = false` only the
// linear part is applied (to transform derivatives).
fn face_uv(f: vec2<f32>, dir: u32, rot: u32, affine: bool) -> vec2<f32> {
    let one = select(0.0, 1.0, affine);
    var uv: vec2<f32>;
    switch dir {
        // east (+x): eu = y, ev = z. u = 1 - z, v = 1 - y.
        case 0u: { uv = vec2(one - f.y, one - f.x); }
        // west (-x): u = z, v = 1 - y.
        case 1u: { uv = vec2(f.y, one - f.x); }
        // up (+y): eu = z, ev = x. u = x, v = z.
        case 2u: { uv = vec2(f.y, f.x); }
        // down (-y): u = x, v = 1 - z.
        case 3u: { uv = vec2(f.y, one - f.x); }
        // south (+z): eu = x, ev = y. u = x, v = 1 - y.
        case 4u: { uv = vec2(f.x, one - f.y); }
        // north (-z): u = 1 - x, v = 1 - y.
        default: { uv = vec2(one - f.x, one - f.y); }
    }
    for (var i = 0u; i < rot; i++) {
        uv = vec2(uv.y, one - uv.x);
    }
    return uv;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
}

fn shade(in: VsOut) -> vec4<f32> {
    // Derivatives must be taken in uniform control flow, before branching.
    let dx = dpdx(in.uv);
    let dy = dpdy(in.uv);
    let flags = in.params.z;
    var uv = in.uv;
    var gx = dx;
    var gy = dy;
    if (flags >> 5u) == KIND_GRID {
        // Tile the texture once per block; gradients of the continuous
        // coordinates avoid mip-level seams at block boundaries.
        let dir = flags & 7u;
        let rot = (flags >> 3u) & 3u;
        uv = face_uv(fract(in.uv), dir, rot, true);
        gx = face_uv(dx, dir, rot, false);
        gy = face_uv(dy, dir, rot, false);
    }
    let texel = textureSampleGrad(block_textures, block_sampler, uv, in.params.x, gx, gy);
    let tint = srgb_to_linear(unpack4x8unorm(tints[in.params.y]).rgb);
    var color = texel.rgb * tint * in.light;
    let d = distance(in.world, g.camera_pos.xyz);
    let fog = clamp(1.0 - exp(-d * g.fog_color.w), 0.0, 1.0);
    color = mix(color, g.fog_color.rgb, fog);
    return vec4<f32>(color, texel.a);
}

@fragment
fn fs_opaque(in: VsOut) -> @location(0) vec4<f32> {
    let c = shade(in);
    if c.a < 0.5 {
        discard;
    }
    return vec4<f32>(c.rgb, 1.0);
}

@fragment
fn fs_translucent(in: VsOut) -> @location(0) vec4<f32> {
    // Premultiplied alpha.
    let c = shade(in);
    return vec4<f32>(c.rgb * c.a, c.a);
}
