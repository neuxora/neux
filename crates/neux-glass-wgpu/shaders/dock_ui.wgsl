// Neux Dock — Original Clean-Room Batched Instanced UI Shader
// Renders `UiQuad` instances: rounded SDF quads, glossy sheen, SDF circles,
// textured icon/text quads, crisp borders, and soft outer glows in premultiplied alpha.

struct UiViewport {
    resolution: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> viewport: UiViewport;

@group(1) @binding(0) var quad_tex: texture_2d<f32>;
@group(1) @binding(1) var quad_sampler: sampler;

struct QuadInstance {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) uv_min: vec2<f32>,
    @location(3) uv_max: vec2<f32>,
    @location(4) color: vec4<f32>,
    @location(5) corner_radius: f32,
    @location(6) border_width: f32,
    @location(7) glow_strength: f32,
    @location(8) flags: u32,
    @location(9) border_color: vec4<f32>,
};

struct UiVertOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_px: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) border_color: vec4<f32>,
    @location(5) params: vec3<f32>, // corner_radius, border_width, glow_strength
    @location(6) @interpolate(flat) flags: u32,
};

const FLAG_TEXTURED: u32 = 1u;
const FLAG_GLOSSY_SHEEN: u32 = 2u;
const FLAG_SDF_CIRCLE: u32 = 4u;
const FLAG_GLASS_RIM: u32 = 8u;

@vertex
fn vs_ui(@builtin(vertex_index) vid: u32, inst: QuadInstance) -> UiVertOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];

    // Expand quad slightly when outer glow is enabled so glow never clips
    let pad = select(1.0, ceil(inst.glow_strength * 14.0) + 2.0, inst.glow_strength > 0.001);
    let expanded_size = inst.size + vec2<f32>(pad * 2.0);
    let local_px = c * expanded_size - vec2<f32>(pad);
    let world_px = inst.pos + local_px;

    let res = max(viewport.resolution, vec2<f32>(1.0, 1.0));
    let ndc_x = (world_px.x / res.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (world_px.y / res.y) * 2.0;

    let norm_uv = local_px / max(inst.size, vec2<f32>(1.0, 1.0));
    let uv = mix(inst.uv_min, inst.uv_max, norm_uv);

    var out: UiVertOut;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.local_px = local_px;
    out.size = inst.size;
    out.uv = uv;
    out.color = inst.color;
    out.border_color = inst.border_color;
    out.params = vec3<f32>(inst.corner_radius, inst.border_width, inst.glow_strength);
    out.flags = inst.flags;
    return out;
}

fn rounded_box_sdf(p: vec2<f32>, half_size: vec2<f32>, r: f32) -> f32 {
    let rad = clamp(r, 0.0, min(half_size.x, half_size.y));
    let q = abs(p) - (half_size - vec2<f32>(rad));
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - rad;
}

@fragment
fn fs_ui(in: UiVertOut) -> @location(0) vec4<f32> {
    let half_size = max(in.size * 0.5, vec2<f32>(0.5, 0.5));
    let centered = in.local_px - half_size;
    let corner_r = in.params.x;
    let border_w = in.params.y;
    let glow_s = in.params.z;

    let is_circle = (in.flags & FLAG_SDF_CIRCLE) != 0u;
    let is_textured = (in.flags & FLAG_TEXTURED) != 0u;
    let has_sheen = (in.flags & FLAG_GLOSSY_SHEEN) != 0u;

    let d = select(
        rounded_box_sdf(centered, half_size, corner_r),
        length(centered) - min(half_size.x, half_size.y),
        is_circle
    );

    // Sample texture unconditionally to keep uniform control flow
    let tex_sample = textureSample(quad_tex, quad_sampler, clamp(in.uv, vec2<f32>(0.0), vec2<f32>(1.0)));

    let fill_mask = smoothstep(0.55, -0.55, d);

    // Soft outer glow outside the shape
    var glow_premul = vec4<f32>(0.0);
    if (glow_s > 0.001 && d > -0.5) {
        let glow_falloff = exp(-max(d, 0.0) * (0.28 / max(glow_s, 0.15)));
        let glow_a = glow_falloff * glow_s * 0.45 * in.color.a;
        glow_premul = vec4<f32>(in.color.rgb * glow_a, glow_a);
    }

    if (fill_mask <= 0.001) {
        return glow_premul;
    }

    // Compute fill color (straight RGB + alpha -> premultiplied)
    var base_rgb: vec3<f32>;
    var base_a: f32;
    if (is_textured) {
        // Textures are uploaded as premultiplied alpha; un-premultiply safely and clamp
        // to [0, 1] so anti-aliased text/SF-symbol edges never blow out or halo when tinted.
        let tex_a = tex_sample.a;
        let tex_rgb = select(
            vec3<f32>(0.0),
            clamp(tex_sample.rgb / max(tex_a, 0.0001), vec3<f32>(0.0), vec3<f32>(1.0)),
            tex_a > 0.0001
        );
        base_rgb = tex_rgb * in.color.rgb;
        base_a = tex_a * in.color.a;
    } else {
        base_rgb = in.color.rgb;
        base_a = in.color.a;
    }

    // Optional macOS-style curved top glossy sheen
    if (has_sheen) {
        let ny = clamp(in.local_px.y / max(in.size.y, 1.0), 0.0, 1.0);
        let nx = clamp(in.local_px.x / max(in.size.x, 1.0), 0.0, 1.0);
        let arc = smoothstep(0.55, 0.0, ny + (nx - 0.5) * (nx - 0.5) * 0.35);
        base_rgb = clamp(base_rgb + vec3<f32>(1.0) * arc * 0.18, vec3<f32>(0.0), vec3<f32>(1.0));
    }

    // Optional inner crisp border
    if (border_w > 0.05 && in.border_color.a > 0.001) {
        let inner_d = d + border_w;
        let border_mask = smoothstep(-0.5, 0.5, inner_d) * fill_mask;
        // A glass rim is brightest where the edge faces the light at the upper left, and opposite it.
        let q = max(abs(centered) - half_size + vec2<f32>(max(corner_r, 1.0)), vec2<f32>(0.0));
        let edge_dir = sign(centered) * q / max(length(q), 0.0001);
        let lit = 0.12 + 0.88 * abs(dot(edge_dir, vec2<f32>(0.70710678, 0.70710678)));
        let rim = select(1.0, lit, (in.flags & FLAG_GLASS_RIM) != 0u);
        let b_a = in.border_color.a * border_mask * rim;
        base_rgb = mix(base_rgb, in.border_color.rgb, b_a);
        base_a = max(base_a, b_a);
    }

    let final_a = clamp(base_a * fill_mask, 0.0, 1.0);
    let shape_premul = vec4<f32>(base_rgb * final_a, final_a);

    // Composite shape over outer glow (premultiplied source-over)
    return shape_premul + glow_premul * (1.0 - shape_premul.a);
}
