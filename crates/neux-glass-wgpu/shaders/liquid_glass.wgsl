// Neux Dock — Original Clean-Room Liquid Glass WGSL Shader
// Passes:
//   1. vs_fullscreen   : Fullscreen triangle vertex generator
//   2. fs_kawase_down  : Dual-Kawase downsample (2-level pyramid, crystal offset ~0.58)
//   3. fs_kawase_up    : Dual-Kawase upsample (8-tap tent filter)
//   4. fs_gaussian_blur: Separable 12-tap Gaussian frost pass (sigma ~0.5 scaled)
//   5. fs_composite    : Continuous squircle SDF, meniscus refraction, prism bevel rim,
//                        cursor droplet swell + velocity lean, audio-reactive rim wave,
//                        3-stop ambient sweep, Fresnel + glossy lip + bottom caustic +
//                        adaptive inner hairline, hollow/matte modes, 2-layer drop shadow.
//                        Mode 3 (iOS-style lens) ports the rounded-rect refraction, dispersion
//                        and highlight of AndroidLiquidGlass, Copyright 2025 Kyant, Apache-2.0
//                        (see THIRD-PARTY-NOTICES.md).

struct FullscreenOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> FullscreenOut {
    var out: FullscreenOut;
    let x = f32(i32(vid & 1u) * 4 - 1);
    let y = f32(i32(vid >> 1u) * 4 - 1);
    out.clip_pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}

// ============================================================================
// Blur Pyramid Passes (Dual-Kawase + Separable 12-Tap Gaussian)
// ============================================================================

struct BlurUniforms {
    texel_size: vec2<f32>,
    direction: vec2<f32>,
    offset: f32,
    sigma: f32,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> blur_u: BlurUniforms;
@group(0) @binding(1) var blur_src: texture_2d<f32>;
@group(0) @binding(2) var blur_sampler: sampler;

@fragment
fn fs_kawase_down(in: FullscreenOut) -> @location(0) vec4<f32> {
    let hp = blur_u.texel_size * blur_u.offset;
    var sum = textureSample(blur_src, blur_sampler, in.uv) * 4.0;
    sum += textureSample(blur_src, blur_sampler, in.uv + vec2<f32>(-hp.x, -hp.y));
    sum += textureSample(blur_src, blur_sampler, in.uv + vec2<f32>( hp.x, -hp.y));
    sum += textureSample(blur_src, blur_sampler, in.uv + vec2<f32>(-hp.x,  hp.y));
    sum += textureSample(blur_src, blur_sampler, in.uv + vec2<f32>( hp.x,  hp.y));
    return sum * 0.125;
}

@fragment
fn fs_kawase_up(in: FullscreenOut) -> @location(0) vec4<f32> {
    let hp = blur_u.texel_size * blur_u.offset;
    var sum = vec4<f32>(0.0);
    sum += textureSample(blur_src, blur_sampler, in.uv + vec2<f32>(-hp.x * 2.0, 0.0));
    sum += textureSample(blur_src, blur_sampler, in.uv + vec2<f32>( hp.x * 2.0, 0.0));
    sum += textureSample(blur_src, blur_sampler, in.uv + vec2<f32>(0.0, -hp.y * 2.0));
    sum += textureSample(blur_src, blur_sampler, in.uv + vec2<f32>(0.0,  hp.y * 2.0));
    sum += textureSample(blur_src, blur_sampler, in.uv + vec2<f32>(-hp.x, -hp.y)) * 2.0;
    sum += textureSample(blur_src, blur_sampler, in.uv + vec2<f32>( hp.x, -hp.y)) * 2.0;
    sum += textureSample(blur_src, blur_sampler, in.uv + vec2<f32>(-hp.x,  hp.y)) * 2.0;
    sum += textureSample(blur_src, blur_sampler, in.uv + vec2<f32>( hp.x,  hp.y)) * 2.0;
    return sum / 12.0;
}

@fragment
fn fs_gaussian_blur(in: FullscreenOut) -> @location(0) vec4<f32> {
    let step_uv = blur_u.texel_size * blur_u.direction * max(blur_u.offset, 0.5);
    let inv_two_sigma_sq = 1.0 / max(2.0 * blur_u.sigma * blur_u.sigma, 0.02);

    var acc = vec4<f32>(0.0);
    var w_sum = 0.0;

    // 12 symmetric taps spanning -5.5 .. +5.5
    for (var i: i32 = 0; i < 6; i = i + 1) {
        let tap = f32(i) + 0.5;
        let norm_t = tap / 5.5;
        let w = exp(-(norm_t * norm_t) * inv_two_sigma_sq);
        let delta = step_uv * tap;
        acc += textureSample(blur_src, blur_sampler, in.uv + delta) * w;
        acc += textureSample(blur_src, blur_sampler, in.uv - delta) * w;
        w_sum += 2.0 * w;
    }

    return acc / max(w_sum, 0.0001);
}

// ============================================================================
// Liquid Glass Composite Pass
// ============================================================================

struct GlassParams {
    resolution: vec2<f32>,
    rect_origin: vec2<f32>,
    rect_size: vec2<f32>,
    corner_radius: f32,
    frost: f32,
    refraction: f32,
    clarity: f32,
    rim_intensity: f32,
    vibrancy: f32,
    opacity: f32,
    time: f32,
    audio_level: f32,
    shadow_strength: f32,
    tint_rgba: vec4<f32>,
    accent_rgba: vec4<f32>,
    cursor_pos: vec2<f32>,
    _pad: vec2<f32>,
};

struct GlassExtendedParams {
    cursor_velocity: vec2<f32>,
    mode: u32,
    ambient_strength: f32,
    ambient_stop0: vec4<f32>,
    ambient_stop1: vec4<f32>,
    ambient_stop2: vec4<f32>,
    refraction_band: f32,
    prism_strength: f32,
    sheen_strength: f32,
    inner_line_strength: f32,
};

@group(0) @binding(0) var<uniform> params: GlassParams;
@group(0) @binding(1) var<uniform> extra: GlassExtendedParams;
@group(0) @binding(2) var bg_sharp: texture_2d<f32>;
@group(0) @binding(3) var bg_blur: texture_2d<f32>;
@group(0) @binding(4) var linear_sampler: sampler;

// Apple-style continuous squircle capsule SDF (G2-blended superellipse corners).
fn squircle_sdf(p: vec2<f32>, half_size: vec2<f32>, raw_radius: f32) -> f32 {
    let r = clamp(raw_radius, 0.0, min(half_size.x, half_size.y));
    let inner = max(half_size - vec2<f32>(r, r), vec2<f32>(0.0));
    let q = abs(p) - inner;
    let outside = max(q, vec2<f32>(0.0));
    let inside = min(max(q.x, q.y), 0.0);

    if (outside.x > 0.0 && outside.y > 0.0 && r > 0.5) {
        // Superellipse exponent n = 3.2 gives smooth continuous corner curvature
        let n = 3.2;
        let norm_v = outside / r;
        let lp = pow(pow(norm_v.x, n) + pow(norm_v.y, n), 1.0 / n);
        let sq_dist = (lp - 1.0) * r;
        let circ_dist = length(outside) - r;
        return mix(circ_dist, sq_dist, 0.65);
    }

    return length(outside) + inside - r;
}

fn squircle_normal(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> vec2<f32> {
    let eps = 0.75;
    let dx = squircle_sdf(p + vec2<f32>(eps, 0.0), half_size, radius)
           - squircle_sdf(p - vec2<f32>(eps, 0.0), half_size, radius);
    let dy = squircle_sdf(p + vec2<f32>(0.0, eps), half_size, radius)
           - squircle_sdf(p - vec2<f32>(0.0, eps), half_size, radius);
    let g = vec2<f32>(dx, dy);
    let len = length(g);
    if (len < 0.0001) {
        return vec2<f32>(0.0, -1.0);
    }
    return g / len;
}

fn boost_vibrancy(rgb: vec3<f32>, amount: f32) -> vec3<f32> {
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let sat = 1.0 + amount * 0.42;
    let boosted = mix(vec3<f32>(luma), rgb, sat);
    // Gentle optical clarity lift without clipping bright wallpapers
    let lifted = boosted + (boosted - vec3<f32>(0.5)) * (amount * 0.06);
    return clamp(lifted, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn sample_backdrop(uv: vec2<f32>, frost_mix: f32) -> vec3<f32> {
    let clamped = clamp(uv, vec2<f32>(0.001), vec2<f32>(0.999));
    let sharp = textureSample(bg_sharp, linear_sampler, clamped).rgb;
    let blurred = textureSample(bg_blur, linear_sampler, clamped).rgb;
    return mix(sharp, blurred, frost_mix);
}

fn two_layer_shadow(
    p: vec2<f32>,
    half_size: vec2<f32>,
    radius: f32,
    capsule_d: f32,
    strength: f32,
) -> f32 {
    if (strength <= 0.001) {
        return 0.0;
    }
    // Mask shadow smoothly outside the glass silhouette so translucent glass
    // never suffers a dark premultiplied-alpha halo along its AA edge.
    let exterior = smoothstep(-0.75, 1.25, capsule_d);
    if (exterior <= 0.001) {
        return 0.0;
    }

    // Layer 1: tight contact shadow anchoring the floating capsule
    let d_contact = squircle_sdf(p - vec2<f32>(0.0, 2.0), half_size, radius);
    let a_contact = exp(-max(d_contact, 0.0) * 0.28) * 0.36;

    // Layer 2: soft wide ambient elevation shadow
    let d_ambient = squircle_sdf(p - vec2<f32>(0.0, 9.0), half_size + vec2<f32>(1.5, 1.5), radius + 1.5);
    let a_ambient = exp(-max(d_ambient, 0.0) * 0.068) * 0.24;

    return clamp((a_contact + a_ambient) * exterior * strength, 0.0, 0.72);
}

// 3-stop ambient color sweep (e.g. album art or subtle ambient shimmer)
fn ambient_sweep(rgb: vec3<f32>, uv_local: vec2<f32>) -> vec3<f32> {
    if (extra.ambient_strength <= 0.001) {
        return rgb;
    }
    let phase = fract(uv_local.x * 0.85 + uv_local.y * 0.15 + sin(params.time * 0.35) * 0.12);
    let sweep_ab = mix(extra.ambient_stop0.rgb, extra.ambient_stop1.rgb, smoothstep(0.0, 0.5, phase));
    let sweep_rgb = mix(sweep_ab, extra.ambient_stop2.rgb, smoothstep(0.5, 1.0, phase));
    return mix(rgb, sweep_rgb, clamp(extra.ambient_strength * 0.42, 0.0, 0.65));
}

// Audio-reactive traveling rim wave
fn audio_rim(local: vec2<f32>, uv_local: vec2<f32>, inner_depth: f32) -> vec3<f32> {
    if (params.audio_level <= 0.005) {
        return vec3<f32>(0.0);
    }
    let angle = atan2(local.y, local.x);
    let wave = 0.5 + 0.5 * sin(angle * 4.0 - params.time * 4.2 + uv_local.x * 6.28318);
    // The louder it is, the brighter the rim and the further its light reaches into the glass.
    let level = clamp(params.audio_level, 0.0, 1.0);
    let rim_band = exp(-inner_depth / (2.5 + 9.0 * level));
    return params.accent_rgba.rgb * rim_band * (0.35 + 0.65 * wave) * level * 0.85;
}

// Outward direction of the lens at `p`: the gradient of a rounded rect whose corners are half
// again as round as the glass, so the bend turns smoothly around them.
fn lens_direction(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> vec2<f32> {
    let r = min(radius * 1.5, min(half_size.x, half_size.y));
    let c = abs(p) - (half_size - vec2<f32>(r));
    let s = select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    if (c.x >= 0.0 || c.y >= 0.0) {
        let v = max(c, vec2<f32>(0.0));
        return s * v / max(length(v), 0.0001);
    }
    return s * select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), c.x > c.y);
}

fn lens_sample(uv: vec2<f32>, frost_mix: f32) -> vec3<f32> {
    let c = clamp(uv, vec2<f32>(0.001), vec2<f32>(0.999));
    return mix(
        textureSampleLevel(bg_sharp, linear_sampler, c, 0.0).rgb,
        textureSampleLevel(bg_blur, linear_sampler, c, 0.0).rgb,
        frost_mix,
    );
}

// iOS-style lens glass. In this mode `refraction_band` is the height of the curved edge in
// physical pixels (20 per logical pixel of rim line) and `inner_line_strength` is the
// brightest luma the glass lets through, or the darkest when negative, which keeps white and
// dark text readable on any desktop.
fn lens_glass(
    frag_px: vec2<f32>,
    res: vec2<f32>,
    local: vec2<f32>,
    half_size: vec2<f32>,
    radius: f32,
    inner_depth: f32,
    uv_local: vec2<f32>,
) -> vec3<f32> {
    let line = max(extra.refraction_band / 20.0, 1.0);
    let band = min(extra.refraction_band, min(half_size.x, half_size.y) * 0.62);
    let dir = lens_direction(local, half_size, radius);

    // Quarter-circle bevel: steepest at the very edge, flat glass past the band.
    let t = clamp(1.0 - inner_depth / max(band, 1.0), 0.0, 1.0);
    // Clearer at the bevel, where no text sits, so the bend itself can be seen.
    let frost_mix = clamp(params.frost * (1.0 - params.clarity * 0.35), 0.0, 1.0) * (1.0 - 0.6 * t);
    let bend = (1.0 - sqrt(max(1.0 - t * t, 0.0))) * band * 3.2 * params.refraction;
    let cursor_vec = frag_px - params.cursor_pos;
    let touch = exp(-dot(cursor_vec, cursor_vec) / (2600.0 * line * line));
    let base = frag_px - dir * bend + cursor_vec * touch * params.refraction * 0.16;

    var rgb = vec3<f32>(0.0);
    if (bend > 0.75) {
        // Seven spectral taps from red to violet, strongest around the corners.
        let corner = abs(local.x * local.y) / (half_size.x * half_size.y);
        let spread = dir * bend * extra.prism_strength * (0.12 + 0.5 * corner);
        for (var i: i32 = 0; i < 7; i = i + 1) {
            let k = 1.0 - f32(i) / 3.0;
            let c = lens_sample((base + spread * k) / res, frost_mix);
            var w = vec3<f32>(0.0, 0.0, 1.0 / 3.0);
            if (i < 3) {
                w = vec3<f32>(1.0 / 3.5, select(1.0 / 3.5, select(1.0 / 7.0, 0.0, i == 0), i < 2), 0.0);
            } else if (i == 3) {
                w = vec3<f32>(0.0, 1.0 / 3.5, 0.0);
            } else if (i == 4) {
                w = vec3<f32>(0.0, 1.0 / 3.5, 1.0 / 3.0);
            } else if (i == 6) {
                w = vec3<f32>(1.0 / 7.0, 0.0, 1.0 / 3.0);
            }
            rgb += c * w;
        }
    } else {
        rgb = lens_sample(base / res, frost_mix);
    }

    let luma_w = vec3<f32>(0.2126, 0.7152, 0.0722);
    rgb = max(mix(vec3<f32>(dot(rgb, luma_w)), rgb, 1.0 + params.vibrancy * 0.9), vec3<f32>(0.0));
    rgb = ambient_sweep(rgb, uv_local);
    rgb = mix(rgb, params.tint_rgba.rgb, clamp(params.tint_rgba.a, 0.0, 0.92));
    // Under white ink, hold back only what is brighter than the limit; under dark ink (negative
    // limit), lift only what is darker. Everything else passes through untouched.
    let limit = max(abs(extra.inner_line_strength), 0.05);
    let luma = max(dot(rgb, luma_w), 0.0001);
    if (extra.inner_line_strength >= 0.0) {
        rgb *= pow(1.0 + pow(luma / limit, 6.0), -1.0 / 6.0);
    } else {
        let lifted = pow(pow(luma, 6.0) + pow(limit, 6.0), 1.0 / 6.0);
        rgb = mix(rgb, vec3<f32>(1.0), clamp((lifted - luma) / max(1.0 - luma, 0.001), 0.0, 1.0));
    }

    // Light from the upper left: a hairline that fades where the edge runs along the light, a
    // soft glow inside the lit edges, and a faint shade under them.
    let facing = dot(dir, vec2<f32>(-0.70710678, -0.70710678));
    let lit = 0.18 + 0.82 * abs(facing);
    let hairline = smoothstep(1.5 * line, 0.35 * line, inner_depth);
    let glow = exp(-inner_depth / (4.0 * line)) * abs(facing);
    let shade = exp(-inner_depth / (9.0 * line)) * max(-facing, 0.0);
    // Glass without a rim fills the screen and has no edge to shade.
    rgb *= 1.0 - shade * 0.16 * step(0.001, params.rim_intensity);
    rgb += vec3<f32>(params.rim_intensity * (hairline * lit * 0.62 + glow * 0.10) + touch * 0.06);
    return rgb + audio_rim(local, uv_local, inner_depth);
}

@fragment
fn fs_composite(in: FullscreenOut) -> @location(0) vec4<f32> {
    let res = max(params.resolution, vec2<f32>(1.0, 1.0));
    let frag_px = in.uv * res;
    let half_size = max(params.rect_size * 0.5, vec2<f32>(1.0, 1.0));
    let center = params.rect_origin + half_size;
    let local = frag_px - center;
    let radius = clamp(params.corner_radius, 0.0, min(half_size.x, half_size.y));

    let d = squircle_sdf(local, half_size, radius);
    let shadow_a = two_layer_shadow(local, half_size, radius, d, params.shadow_strength);
    let shadow_premul = vec4<f32>(0.0, 0.0, 0.0, shadow_a);

    // Early out completely outside shadow & capsule
    if (d > 52.0 && shadow_a < 0.002) {
        return vec4<f32>(0.0);
    }

    let mask = smoothstep(0.55, -0.55, d);
    if (mask <= 0.001) {
        return shadow_premul;
    }

    let normal = squircle_normal(local, half_size, radius);
    let uv_local = clamp((local + half_size) / max(params.rect_size, vec2<f32>(1.0)), vec2<f32>(0.0), vec2<f32>(1.0));
    let inner_depth = max(-d, 0.0);

    // ------------------------------------------------------------------------
    // Mode 1: Hollow Hairline Mode
    // ------------------------------------------------------------------------
    if (extra.mode == 1u) {
        let ring = smoothstep(1.6, 0.4, abs(d + 0.75));
        let top_bias = smoothstep(1.0, 0.0, uv_local.y) * 0.35 + 0.65;
        let hairline_rgb = mix(vec3<f32>(1.0), params.accent_rgba.rgb, 0.25) * top_bias;
        let hairline_a = ring * clamp(params.rim_intensity + 0.35, 0.2, 0.95) * params.opacity;
        let out_a = hairline_a + shadow_a * (1.0 - hairline_a);
        let out_rgb = hairline_rgb * hairline_a;
        return vec4<f32>(out_rgb, out_a);
    }

    // ------------------------------------------------------------------------
    // Mode 2: Solid Matte Mode
    // ------------------------------------------------------------------------
    if (extra.mode == 2u) {
        var matte_rgb = params.tint_rgba.rgb;
        // Subtle vertical studio shading
        let top_sheen = (1.0 - uv_local.y) * 0.06 * extra.sheen_strength;
        matte_rgb += vec3<f32>(top_sheen);

        // Crisp 1px inner rim
        let rim = smoothstep(1.6, 0.0, inner_depth);
        let rim_color = mix(vec3<f32>(1.0), params.accent_rgba.rgb, 0.2);
        matte_rgb = mix(matte_rgb, rim_color, rim * params.rim_intensity * 0.32);

        let matte_a = clamp(params.opacity, 0.0, 1.0) * mask;
        let out_rgb = matte_rgb * matte_a;
        let out_a = matte_a + shadow_a * (1.0 - matte_a);
        return vec4<f32>(out_rgb, out_a);
    }

    // ------------------------------------------------------------------------
    // Mode 3: iOS-style Lens Mode
    // ------------------------------------------------------------------------
    if (extra.mode == 3u) {
        let lens_rgb = lens_glass(frag_px, res, local, half_size, radius, inner_depth, uv_local);
        let lens_a = clamp(params.opacity, 0.0, 1.0) * mask;
        return vec4<f32>(
            clamp(lens_rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * lens_a,
            lens_a + shadow_a * (1.0 - lens_a),
        );
    }

    // ------------------------------------------------------------------------
    // Mode 0: Liquid Glass Mode
    // ------------------------------------------------------------------------
    let band = max(extra.refraction_band, 4.0);
    let edge_t = clamp(1.0 - inner_depth / band, 0.0, 1.0);
    // Curved meniscus lens displacement (quartic edge bend)
    let meniscus_curve = edge_t * edge_t * (3.0 - 2.0 * edge_t);
    let meniscus_px = -normal * meniscus_curve * params.refraction * 14.0;

    // Cursor droplet swell + velocity lean
    let cursor_delta = frag_px - params.cursor_pos;
    let vel = extra.cursor_velocity;
    let vel_mag = length(vel);
    let lean_shift = select(vec2<f32>(0.0), (vel / max(vel_mag, 0.001)) * min(vel_mag, 24.0) * 0.35, vel_mag > 0.01);
    let droplet_vec = cursor_delta - lean_shift;
    let droplet_r = 56.0;
    let droplet_dist_sq = dot(droplet_vec, droplet_vec);
    let droplet_falloff = exp(-droplet_dist_sq / (droplet_r * droplet_r));
    let droplet_px = (droplet_vec / max(droplet_r, 1.0)) * droplet_falloff * params.refraction * 10.0;

    let base_disp_uv = (meniscus_px + droplet_px) / res;
    let frost_mix = clamp(params.frost * (1.0 - params.clarity * 0.35), 0.0, 1.0);

    // Chromatic prism bevel dispersion along meniscus rim (subtle optical glass)
    let prism_disp = normal * (meniscus_curve * extra.prism_strength * params.refraction * 2.2) / res;
    let sample_r = sample_backdrop(in.uv + base_disp_uv + prism_disp, frost_mix).r;
    let sample_g = sample_backdrop(in.uv + base_disp_uv, frost_mix).g;
    let sample_b = sample_backdrop(in.uv + base_disp_uv - prism_disp, frost_mix).b;
    var glass_rgb = vec3<f32>(sample_r, sample_g, sample_b);

    // Vibrancy & clarity lift
    glass_rgb = boost_vibrancy(glass_rgb, params.vibrancy);
    let bg_luma = dot(glass_rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let dark_desktop = smoothstep(0.45, 0.15, bg_luma);
    let bright_desktop = smoothstep(0.55, 0.85, bg_luma);

    // Glass body tint + adaptive contrast scrim over bright/white desktops + subtle convex slab sheen
    let tint_a = clamp(params.tint_rgba.a, 0.0, 0.92);
    glass_rgb = mix(glass_rgb, params.tint_rgba.rgb, tint_a);
    glass_rgb = mix(glass_rgb, vec3<f32>(0.05, 0.06, 0.10), bright_desktop * 0.42);
    let slab_grad = mix(0.016, -0.008, uv_local.y) * extra.sheen_strength * (1.0 - bright_desktop * 0.45);
    glass_rgb += vec3<f32>(slab_grad);

    glass_rgb = ambient_sweep(glass_rgb, uv_local);

    // Subtle smoked-obsidian Fresnel edge highlight (calibrated to ~0.08, no milky haze)
    let fresnel = pow(edge_t, 2.8) * params.rim_intensity;
    let fresnel_gain = mix(0.06, 0.10, dark_desktop) * (1.0 - bright_desktop * 0.30);
    glass_rgb += vec3<f32>(1.0) * fresnel * fresnel_gain;

    // Razor-thin 1px top specular glass lip (narrow arc, never a thick milky band)
    let top_edge = smoothstep(0.18, 0.0, uv_local.y) * smoothstep(1.35, 0.0, inner_depth);
    let top_lip_gain = mix(0.08, 0.12, dark_desktop) * (1.0 - bright_desktop * 0.22);
    glass_rgb += vec3<f32>(1.0, 1.0, 1.0) * top_edge * extra.sheen_strength * top_lip_gain;

    // Subtle bottom caustic internal light bounce
    let bottom_caustic = smoothstep(0.78, 1.0, uv_local.y) * smoothstep(6.0, 0.5, inner_depth);
    let caustic_tint = mix(vec3<f32>(0.94, 0.98, 1.0), params.accent_rgba.rgb, 0.28);
    glass_rgb += caustic_tint * bottom_caustic * extra.sheen_strength * 0.06;

    // Cursor droplet specular glint
    let droplet_glint = droplet_falloff * (0.04 + 0.06 * clamp(vel_mag / 20.0, 0.0, 1.0));
    glass_rgb += vec3<f32>(1.0) * droplet_glint * extra.sheen_strength;

    glass_rgb += audio_rim(local, uv_local, inner_depth);

    // Razor-thin 1px outer specular glass rim + adaptive inner definition hairline
    let outer_rim = smoothstep(1.15, 0.0, inner_depth);
    let rim_bright = mix(0.14, 0.28, smoothstep(0.82, 0.18, uv_local.y)) * (1.0 + dark_desktop * 0.12);
    glass_rgb += vec3<f32>(1.0) * outer_rim * params.rim_intensity * rim_bright;

    // Adaptive inner definition line (darkens subtly over bright wallpapers so edge stays crisp)
    let inner_line = smoothstep(2.0, 0.65, abs(inner_depth - 1.15));
    glass_rgb *= 1.0 - inner_line * bright_desktop * extra.inner_line_strength * 0.36;

    glass_rgb = clamp(glass_rgb, vec3<f32>(0.0), vec3<f32>(1.0));

    let glass_a = clamp(params.opacity, 0.0, 1.0) * mask;
    let out_rgb = glass_rgb * glass_a;
    let out_a = glass_a + shadow_a * (1.0 - glass_a);
    return vec4<f32>(out_rgb, out_a);
}
