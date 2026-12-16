// Neux Dock — Original Clean-Room macOS Genie Minimize/Restore Mesh Warp Shader
// Smooth S-curve cubic Bezier funnel driven by `GenieFrame`.

struct GenieFrame {
    progress: f32,
    direction: f32,
    dock_edge: u32,
    _pad0: u32,
    source_rect: vec4<f32>, // x, y, w, h
    target_rect: vec4<f32>, // x, y, w, h
};

struct GenieViewport {
    resolution: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> frame: GenieFrame;
@group(0) @binding(1) var<uniform> viewport: GenieViewport;

@group(1) @binding(0) var window_tex: texture_2d<f32>;
@group(1) @binding(1) var window_sampler: sampler;

struct GenieVertOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) shade: f32,
    @location(2) alpha: f32,
};

const GRID_COLS: u32 = 24u;
const GRID_ROWS: u32 = 32u;

// Smooth cubic S-curve Bezier ease in [0, 1]
fn bezier_s_curve(t: f32) -> f32 {
    let x = clamp(t, 0.0, 1.0);
    let u = 1.0 - x;
    // Control points P0=0, P1=0.05, P2=0.95, P3=1.0
    return 3.0 * u * u * x * 0.05 + 3.0 * u * x * x * 0.95 + x * x * x;
}

@vertex
fn vs_genie(@builtin(vertex_index) vid: u32) -> GenieVertOut {
    let cell = vid / 6u;
    let tri_v = vid % 6u;
    let col = cell % GRID_COLS;
    let row = cell / GRID_COLS;

    var offsets = array<vec2<u32>, 6>(
        vec2<u32>(0u, 0u),
        vec2<u32>(1u, 0u),
        vec2<u32>(0u, 1u),
        vec2<u32>(1u, 0u),
        vec2<u32>(1u, 1u),
        vec2<u32>(0u, 1u),
    );
    let off = offsets[tri_v];
    let u = f32(col + off.x) / f32(GRID_COLS);
    let v = f32(row + off.y) / f32(GRID_ROWS);

    // Effective progress in [0, 1]: 0 = full window, 1 = tucked into dock icon
    let p = clamp(frame.progress, 0.0, 1.0);

    // Phase 1: funnel pinch (0.0 -> 0.55); Phase 2: suction slide (0.25 -> 1.0)
    let pinch_phase = bezier_s_curve(p / 0.55);
    let slide_phase = bezier_s_curve((p - 0.25) / 0.75);

    let src_min = frame.source_rect.xy;
    let src_max = frame.source_rect.xy + frame.source_rect.zw;
    let dst_min = frame.target_rect.xy;
    let dst_max = frame.target_rect.xy + frame.target_rect.zw;

    var pos = vec2<f32>(0.0);
    var bend_amount = 0.0;

    if (frame.dock_edge == 0u || frame.dock_edge == 1u) {
        // Vertical suction: 0 = Bottom (y grows toward dock), 1 = Top (y shrinks toward dock)
        let toward_dock = select(1.0 - v, v, frame.dock_edge == 0u);
        let funnel_t = bezier_s_curve(toward_dock) * pinch_phase;
        let left_x = mix(src_min.x, dst_min.x, funnel_t);
        let right_x = mix(src_max.x, dst_max.x, funnel_t);
        let x = mix(left_x, right_x, u);

        let y_src = mix(src_min.y, src_max.y, v);
        let y_dst = select(dst_min.y, dst_max.y, frame.dock_edge == 0u);
        // Leading edge enters dock earlier than trailing edge
        let local_slide = clamp(slide_phase * (0.85 + 0.30 * toward_dock), 0.0, 1.0);
        let y = mix(y_src, y_dst, bezier_s_curve(local_slide));

        pos = vec2<f32>(x, y);
        bend_amount = funnel_t * (1.0 - abs(u - 0.5) * 2.0);
    } else {
        // Horizontal suction: 2 = Left (x shrinks toward dock), 3 = Right (x grows toward dock)
        let toward_dock = select(u, 1.0 - u, frame.dock_edge == 2u);
        let funnel_t = bezier_s_curve(toward_dock) * pinch_phase;
        let top_y = mix(src_min.y, dst_min.y, funnel_t);
        let bot_y = mix(src_max.y, dst_max.y, funnel_t);
        let y = mix(top_y, bot_y, v);

        let x_src = mix(src_min.x, src_max.x, u);
        let x_dst = select(dst_max.x, dst_min.x, frame.dock_edge == 2u);
        let local_slide = clamp(slide_phase * (0.85 + 0.30 * toward_dock), 0.0, 1.0);
        let x = mix(x_src, x_dst, bezier_s_curve(local_slide));

        pos = vec2<f32>(x, y);
        bend_amount = funnel_t * (1.0 - abs(v - 0.5) * 2.0);
    }

    let res = max(viewport.resolution, vec2<f32>(1.0, 1.0));
    let ndc_x = (pos.x / res.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (pos.y / res.y) * 2.0;

    var out: GenieVertOut;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.uv = vec2<f32>(u, v);
    out.shade = 1.0 - bend_amount * 0.14;
    out.alpha = 1.0 - smoothstep(0.84, 1.0, p);
    return out;
}

@fragment
fn fs_genie(in: GenieVertOut) -> @location(0) vec4<f32> {
    let tex = textureSample(window_tex, window_sampler, in.uv);

    // Subtle soft anti-aliased edge feathering on the warped window sheet
    let edge_u = min(in.uv.x, 1.0 - in.uv.x);
    let edge_v = min(in.uv.y, 1.0 - in.uv.y);
    let edge_mask = smoothstep(0.0, 0.008, min(edge_u, edge_v));

    let final_a = clamp(tex.a * in.alpha * edge_mask, 0.0, 1.0);
    let rgb = tex.rgb * in.shade;
    return vec4<f32>(rgb * final_a, final_a);
}
