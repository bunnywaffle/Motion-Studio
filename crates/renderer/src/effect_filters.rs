//! GPU filter library: every effect as a WGSL snippet.
//!
//! The viewport previews effects on the CPU (`process_color` / the
//! application rasterizer) while export runs on the GPU. This module is
//! the shared contract between the two: each effect has a WGSL function
//! implementing EXACTLY the same math as its CPU twin (same constants,
//! same `/100` scalings, same clamps), and `compose_chain` stitches a
//! list of effects into one fragment-stage filter function.
//!
//! Two snippet kinds exist because geometry and color compose
//! differently:
//! - [`UvFilter`]s remap `uv` before the source is sampled (perspective
//!   skew, tiler mirror, warp field). The composer folds them in listed
//!   order into a single pre-sample transform.
//! - [`ColorFilter`]s map sampled `(uv, color)` to a new color and chain
//!   in listed order afterwards.
//!
//! Spatial passes (gaussian blur, drop-shadow softness, bloom radius)
//! stay multi-tap GPU passes (`BLUR_WGSL`, screen-merge) or CPU
//! convolution in previews; their scalar cores live here. Gaussian blur
//! itself already ships as [`crate::blur::BLUR_WGSL`].
//!
//! Every snippet is validated by [`validate_all`] with the naga WGSL
//! frontend (CPU-only, no adapter needed), and each carries its CPU
//! parity note.

/// A WGSL color-mapping filter: `(uv, color) -> color`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorFilter {
    /// Stable id (`"tint"`, `"exposure"`, ...).
    pub id: &'static str,
    /// WGSL function source (self-contained, no bindings).
    pub wgsl: &'static str,
}

/// A WGSL uv-remap filter: `uv -> uv`, applied pre-sample in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UvFilter {
    /// Stable id (`"perspective"`, `"tiler"`, `"warp"`).
    pub id: &'static str,
    /// WGSL function source (self-contained, no bindings).
    pub wgsl: &'static str,
}

macro_rules! color_filter {
    ($id:literal, $src:literal) => {
        ColorFilter {
            id: $id,
            wgsl: $src,
        }
    };
}

macro_rules! uv_filter {
    ($id:literal, $src:literal) => {
        UvFilter {
            id: $id,
            wgsl: $src,
        }
    };
}

// ---------------------------------------------------------------------------
// Color filters (mirror `process_color` exactly)
// ---------------------------------------------------------------------------

/// Brightness (-100..100) + contrast (-100..100).
pub fn brightness_contrast() -> ColorFilter {
    color_filter!(
        "brightness_contrast",
        r#"fn fx_brightness_contrast(uv: vec2<f32>, color: vec4<f32>, brightness: f32, contrast: f32) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let b = brightness / 100.0;
    let k = max(1.0 + contrast / 100.0, 0.0);
    let rgb = (color.rgb - vec3<f32>(0.5)) * k + vec3<f32>(0.5) + vec3<f32>(b);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Two-color luminance tint with amount (0..100).
pub fn tint() -> ColorFilter {
    color_filter!(
        "tint",
        r#"fn fx_tint(uv: vec2<f32>, color: vec4<f32>, map_black: vec3<f32>, map_white: vec3<f32>, amount: f32) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let t = clamp(amount / 100.0, 0.0, 1.0);
    let lum = dot(color.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let mapped = map_black * (1.0 - lum) + map_white * lum;
    return vec4<f32>(mix(color.rgb, mapped, t), color.a);
}"#
    )
}

/// Channel invert with amount (0..100).
pub fn invert() -> ColorFilter {
    color_filter!(
        "invert",
        r#"fn fx_invert(uv: vec2<f32>, color: vec4<f32>, amount: f32) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let t = clamp(amount / 100.0, 0.0, 1.0);
    return vec4<f32>(mix(color.rgb, vec3<f32>(1.0) - color.rgb, t), color.a);
}"#
    )
}

/// Legacy 4-param custom shader grade (matches the CPU approximation).
pub fn custom_grade() -> ColorFilter {
    color_filter!(
        "custom_grade",
        r#"fn fx_custom_grade(uv: vec2<f32>, color: vec4<f32>, p1: f32, p2: f32, p3: f32, p4: f32) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let gain = 1.0 + p2 / 100.0;
    let shift = p3 / 100.0;
    var mod_alpha = 1.0;
    if (p4 != 0.0) {
        mod_alpha = clamp(p4 / 100.0, 0.0, 1.0);
    }
    let r = clamp(color.r * gain + shift, 0.0, 1.0);
    let g = clamp(color.g * gain, 0.0, 1.0);
    let b = clamp(color.b * gain - shift * 0.5, 0.0, 1.0);
    return vec4<f32>(r, g, b, clamp(color.a * mod_alpha, 0.0, 1.0));
}"#
    )
}

/// Displacement tint-shift core (legacy preview approximation; true
/// luminance-driven displacement is a raster resample pass).
pub fn displacement() -> ColorFilter {
    color_filter!(
        "displacement",
        r#"fn fx_displacement(uv: vec2<f32>, color: vec4<f32>, max_h: f32, max_v: f32) -> vec4<f32> {
    let shift_r = max_h * 0.002;
    let shift_b = max_v * 0.002;
    return vec4<f32>(
        clamp(color.r * (1.0 + shift_r), 0.0, 1.0),
        color.g,
        clamp(color.b * (1.0 - shift_b), 0.0, 1.0),
        color.a
    );
}"#
    )
}

/// Chroma key (distance in RGB, tolerance/feather 0..100).
pub fn chroma_key() -> ColorFilter {
    color_filter!(
        "chroma_key",
        r#"fn fx_chroma_key(uv: vec2<f32>, color: vec4<f32>, key_color: vec3<f32>, tolerance: f32, feather: f32) -> vec4<f32> {
    let dist = length(color.rgb - key_color);
    let tol = max(tolerance / 100.0, 0.01);
    let f = max(feather / 100.0, 0.001);
    if (dist < tol) {
        var alpha_mult = 0.0;
        let edge = max(tol - f, 0.0);
        if (dist >= edge) {
            alpha_mult = clamp((dist - edge) / f, 0.0, 1.0);
        }
        return vec4<f32>(color.rgb, color.a * alpha_mult);
    }
    return color;
}"#
    )
}

/// Luma key (threshold 0..100 as fraction, feather ramp).
pub fn luma_key() -> ColorFilter {
    color_filter!(
        "luma_key",
        r#"fn fx_luma_key(uv: vec2<f32>, color: vec4<f32>, threshold: f32, feather: f32) -> vec4<f32> {
    let lum = dot(color.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let cut = clamp(threshold / 100.0, 0.0, 1.0);
    let f = max(feather / 100.0, 0.001);
    if (lum < cut) {
        var alpha_mult = 0.0;
        let edge = max(cut - f, 0.0);
        if (lum >= edge) {
            alpha_mult = clamp((lum - edge) / f, 0.0, 1.0);
        }
        return vec4<f32>(color.rgb, color.a * alpha_mult);
    }
    return color;
}"#
    )
}

/// Swap pixels near one color to another (tolerance + feather falloff).
pub fn swap_color() -> ColorFilter {
    color_filter!(
        "swap_color",
        r#"fn fx_swap_color(uv: vec2<f32>, color: vec4<f32>, from_color: vec3<f32>, to_color: vec3<f32>, tolerance: f32, feather: f32) -> vec4<f32> {
    let dist = length(color.rgb - from_color);
    let tol = max(tolerance / 100.0, 0.001);
    let f = max(feather / 100.0, 0.001);
    let m = clamp((tol + f - dist) / f, 0.0, 1.0);
    if (m <= 0.0) {
        return color;
    }
    return vec4<f32>(clamp(mix(color.rgb, to_color, m), vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Value-hash film grain (CPU parity; amount 0..100, monochrome flag).
pub fn noise() -> ColorFilter {
    color_filter!(
        "noise",
        r#"fn fx_noise_hash(n: f32) -> f32 {
    return fract(sin(n) * 43758.5453);
}
fn fx_noise(uv: vec2<f32>, color: vec4<f32>, amount: f32, monochrome: f32) -> vec4<f32> {
    let k = clamp(amount / 100.0, 0.0, 1.0);
    if (monochrome > 0.5) {
        let n = fx_noise_hash(color.r * 12.9898 + color.g * 78.233 + color.b * 45.164) - 0.5;
        return vec4<f32>(clamp(color.rgb + vec3<f32>(n * k), vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
    }
    let nr = fx_noise_hash(color.r * 12.9898) - 0.5;
    let ng = fx_noise_hash(color.g * 78.233) - 0.5;
    let nb = fx_noise_hash(color.b * 45.164) - 0.5;
    return vec4<f32>(clamp(color.rgb + vec3<f32>(nr, ng, nb) * k, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Checkerboard generator (uv-space cells).
pub fn checkerboard() -> ColorFilter {
    color_filter!(
        "checkerboard",
        r#"fn fx_checkerboard(uv: vec2<f32>, color: vec4<f32>, cells: vec2<f32>, color_a: vec3<f32>, color_b: vec3<f32>, alpha: f32) -> vec4<f32> {
    let cell = vec2<i32>(i32(floor(uv.x * cells.x)), i32(floor(uv.y * cells.y)));
    let pick_b = (cell.x + cell.y) % 2 == 0;
    let rgb = mix(color_a, color_b, mix(0.0, 1.0, f32(pick_b)));
    return vec4<f32>(rgb, alpha);
}"#
    )
}

/// Linear gradient generator (angle in radians, uv-space).
pub fn gradient_ramp() -> ColorFilter {
    color_filter!(
        "gradient_ramp",
        r#"fn fx_gradient_ramp(uv: vec2<f32>, color: vec4<f32>, color_a: vec3<f32>, color_b: vec3<f32>, angle: f32, fill_alpha: f32) -> vec4<f32> {
    let d = vec2<f32>(cos(angle), sin(angle));
    let t = clamp(dot(uv - vec2<f32>(0.5), d) + 0.5, 0.0, 1.0);
    // Fill Alpha: the ramp replaces alpha (full-canvas); off keeps dest
    // alpha and tints only the existing coverage (straight space; the
    // write-back re-premultiplies).
    let a = select(color.a, 1.0, fill_alpha >= 0.5);
    return vec4<f32>(mix(color_a, color_b, t), a);
}"#
    )
}

/// Highlight bloom lift (radius stays a separate blur pass).
pub fn bloom() -> ColorFilter {
    color_filter!(
        "bloom",
        r#"fn fx_bloom(uv: vec2<f32>, color: vec4<f32>, glow: vec3<f32>, intensity: f32) -> vec4<f32> {
    let k = clamp(intensity / 100.0, 0.0, 1.0);
    let lifted = vec3<f32>(1.0) - (vec3<f32>(1.0) - color.rgb) * (vec3<f32>(1.0) - glow * k);
    return vec4<f32>(clamp(lifted, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Exposure gain in EV stops.
pub fn exposure() -> ColorFilter {
    color_filter!(
        "exposure",
        r#"fn fx_exposure(uv: vec2<f32>, color: vec4<f32>, ev: f32) -> vec4<f32> {
    let gain = exp2(clamp(ev, -10.0, 10.0));
    return vec4<f32>(clamp(color.rgb * gain, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Vibrance: saturation weighted toward muted colors.
pub fn vibrance() -> ColorFilter {
    color_filter!(
        "vibrance",
        r#"fn fx_vibrance(uv: vec2<f32>, color: vec4<f32>, vibrance: f32) -> vec4<f32> {
    let v = clamp(vibrance / 100.0, -1.0, 1.0);
    let lum = dot(color.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let sat = clamp(max(color.r, max(color.g, color.b)) - min(color.r, min(color.g, color.b)), 0.0, 1.0);
    let boost = 1.0 + v * (1.0 - sat);
    let rgb = vec3<f32>(lum) + (color.rgb - vec3<f32>(lum)) * boost;
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Levels: input-range remap + gamma + output range (CPU parity).
pub fn levels() -> ColorFilter {
    color_filter!(
        "levels",
        r#"fn fx_levels(uv: vec2<f32>, color: vec4<f32>, in_black: f32, in_white: f32, gamma: f32, out_black: f32, out_white: f32) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let ib = clamp(in_black / 255.0, 0.0, 1.0);
    let iw = clamp(in_white / 255.0, 0.0, 1.0);
    let ob = clamp(out_black / 255.0, 0.0, 1.0);
    let ow = clamp(out_white / 255.0, 0.0, 1.0);
    // CPU twin (`process_color::Levels`) steps to 0/1 per channel when the
    // input span degenerates instead of dividing: replicate exactly.
    let span = iw - ib;
    var t: vec3<f32>;
    if (abs(span) < 0.00001) {
        t = vec3<f32>(select(0.0, 1.0, color.r > ib), select(0.0, 1.0, color.g > ib), select(0.0, 1.0, color.b > ib));
    } else {
        t = clamp((color.rgb - vec3<f32>(ib)) / vec3<f32>(span), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    let g = pow(t, vec3<f32>(1.0 / clamp(gamma, 0.1, 9.9)));
    let rgb = clamp(vec3<f32>(ob) + g * (vec3<f32>(ow) - vec3<f32>(ob)), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, color.a);
}"#
    )
}

/// Hue shift + saturation scale + lightness offset (CPU parity).
pub fn hue_saturation() -> ColorFilter {
    color_filter!(
        "hue_saturation",
        r#"fn fx_hsl_hue(h: f32, s: f32, l: f32, n: f32) -> f32 {
    let k = (n + h * 12.0) % 12.0;
    let a = s * min(l, 1.0 - l);
    return l - a * max(-1.0, min(min(k - 3.0, 9.0 - k), 1.0));
}
fn fx_hue_saturation(uv: vec2<f32>, color: vec4<f32>, hue_shift: f32, saturation: f32, lightness: f32) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let mx = max(color.r, max(color.g, color.b));
    let mn = min(color.r, min(color.g, color.b));
    var h = 0.0;
    var s = 0.0;
    let l = (mx + mn) * 0.5;
    let d = mx - mn;
    if (d > 0.000001) {
        if (l > 0.5) {
            s = d / max(2.0 - mx - mn, 0.000001);
        } else {
            s = d / max(mx + mn, 0.000001);
        }
        if (mx == color.r) {
            h = (color.g - color.b) / d;
            if (color.g < color.b) {
                h = h + 6.0;
            }
        } else if (mx == color.g) {
            h = (color.b - color.r) / d + 2.0;
        } else {
            h = (color.r - color.g) / d + 4.0;
        }
        h = h / 6.0;
    }
    let h2 = (h + hue_shift / 360.0) % 1.0;
    let s2 = clamp(s * (1.0 + saturation / 100.0), 0.0, 1.0);
    let l2 = clamp(l + lightness / 100.0, 0.0, 1.0);
    let hh = (h2 + 1.0) % 1.0;
    let r = fx_hsl_hue(hh, s2, l2, 0.0);
    let g = fx_hsl_hue(hh, s2, l2, 8.0);
    let b = fx_hsl_hue(hh, s2, l2, 4.0);
    return vec4<f32>(clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Edge vignette (CPU parity; needs uv, hence a color filter).
pub fn vignette() -> ColorFilter {
    color_filter!(
        "vignette",
        r#"fn fx_vignette(uv: vec2<f32>, color: vec4<f32>, amount: f32, softness: f32) -> vec4<f32> {
    let k = clamp(amount / 100.0, 0.0, 1.0);
    let soft = clamp(softness / 100.0, 0.0, 1.0);
    let inner = 0.5 * (1.0 - soft * 0.85);
    let outer = 0.5 + 0.28 * (1.0 - soft * 0.4);
    let d = length((uv - vec2<f32>(0.5)) * 2.0) / 1.41421356;
    let t = clamp((d - inner) / max(outer - inner, 0.001), 0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t);
    return vec4<f32>(color.rgb * (1.0 - k * s), color.a);
}"#
    )
}

/// Drop-shadow alpha core (offset/blur are separate passes).
pub fn drop_shadow_core() -> ColorFilter {
    color_filter!(
        "drop_shadow_core",
        r#"fn fx_drop_shadow_core(uv: vec2<f32>, color: vec4<f32>, shadow_color: vec3<f32>, opacity: f32) -> vec4<f32> {
    let a = clamp(opacity / 100.0, 0.0, 1.0) * 0.75;
    return vec4<f32>(shadow_color, color.a * a);
}"#
    )
}

// ---------------------------------------------------------------------------
// UV filters (pre-sample remaps, applied in listed order)
// ---------------------------------------------------------------------------

/// Skew about uv center (degrees).
pub fn perspective() -> UvFilter {
    uv_filter!(
        "perspective",
        r#"fn fx_uv_perspective(uv: vec2<f32>, skew_x_deg: f32, skew_y_deg: f32) -> vec2<f32> {
    let sx = clamp(tan(radians(clamp(skew_x_deg, -60.0, 60.0))), -2.0, 2.0);
    let sy = clamp(tan(radians(clamp(skew_y_deg, -60.0, 60.0))), -2.0, 2.0);
    let p = uv - vec2<f32>(0.5);
    return vec2<f32>(p.x + sx * p.y, sy * p.x + p.y) + vec2<f32>(0.5);
}"#
    )
}

/// Advanced mosaic tiler with grid/radial/hex/triangle modes, cell shapes, mirroring, and randomization.
pub fn tiler() -> UvFilter {
    uv_filter!(
        "tiler",
        r#"fn fx_tile_hash22(p: vec2<f32>, s: f32) -> vec2<f32> {
    let p3 = fract(vec3<f32>(p.xyx) * vec3<f32>(443.897, 441.423, 437.195) + vec3<f32>(s * 19.19, s * 7.31, s * 13.73));
    let d = dot(p3, p3.yzx + 19.19);
    return fract((p3.xx + vec2<f32>(p3.y, p3.z)) * d);
}

fn fx_tiler_inside_shape(q: vec2<f32>, shape: f32) -> bool {
    let s = floor(shape + 0.5);
    if (s == 0.0) {
        return abs(q.x) <= 0.5 && abs(q.y) <= 0.5;
    } else if (s == 1.0) {
        return (abs(q.x) + abs(q.y)) <= 0.5;
    } else if (s == 2.0) {
        return length(q) <= 0.5;
    } else if (s == 3.0) {
        let px = abs(q.x);
        return q.y >= -0.35 && (px * 1.7320508 + q.y) <= 0.5;
    } else if (s == 4.0) {
        let px = abs(q.x);
        let py = abs(q.y);
        return px <= 0.45 && (px * 0.5 + py * 0.8660254) <= 0.45;
    }
    return true;
}

fn fx_uv_tiler(
    uv: vec2<f32>,
    tiles_x: f32,
    tiles_y: f32,
    mode: f32,
    mirror: f32,
    offset_x: f32,
    offset_y: f32,
    cell_shape: f32,
    seed: f32,
    amount: f32
) -> vec2<f32> {
    let tx = clamp(floor(tiles_x), 1.0, 64.0);
    let ty = clamp(floor(tiles_y), 1.0, 64.0);
    let m = floor(mode + 0.5);
    let off = vec2<f32>(offset_x, offset_y);

    var cell_id = vec2<f32>(0.0);
    var local_uv = vec2<f32>(0.0);

    if (m == 1.0) {
        let center = uv - vec2<f32>(0.5, 0.5);
        let radius = length(center) * 2.0;
        let phi = atan2(center.y, center.x);
        let ang = phi / 6.28318530718 + 0.5;
        let p = vec2<f32>(ang * tx + off.x, radius * ty + off.y);
        cell_id = floor(p);
        local_uv = fract(p);
    } else if (m == 2.0) {
        let r3 = 1.7320508;
        let p = (uv + off) * vec2<f32>(tx, ty * r3);
        let r = vec2<f32>(1.0, r3);
        let h = r * 0.5;
        let a = p - r * floor(p / r);
        let b = (p - h) - r * floor((p - h) / r);
        let p_a = a - h;
        let p_b = b - h;
        if (dot(p_a, p_a) < dot(p_b, p_b)) {
            cell_id = floor(p / r);
            local_uv = p_a / vec2<f32>(1.0, r3) + vec2<f32>(0.5);
        } else {
            cell_id = floor((p - h) / r) + vec2<f32>(0.5, 0.5);
            local_uv = p_b / vec2<f32>(1.0, r3) + vec2<f32>(0.5);
        }
    } else if (m == 3.0) {
        let p = uv * vec2<f32>(tx, ty) + off;
        let quad_id = floor(p);
        var f = fract(p);
        var tid = quad_id * 2.0;
        if (f.x + f.y > 1.0) {
            tid.x += 1.0;
            f = vec2<f32>(1.0 - f.x, 1.0 - f.y);
        }
        cell_id = tid;
        local_uv = f;
    } else {
        let p = uv * vec2<f32>(tx, ty) + off;
        cell_id = floor(p);
        local_uv = fract(p);
    }

    if (mirror > 0.5) {
        let ax = abs(cell_id.x);
        let ay = abs(cell_id.y);
        let ix = ax - 2.0 * floor(ax * 0.5);
        let iy = ay - 2.0 * floor(ay * 0.5);
        if (ix >= 0.5 && ix < 1.5) {
            local_uv.x = 1.0 - local_uv.x;
        }
        if (iy >= 0.5 && iy < 1.5) {
            local_uv.y = 1.0 - local_uv.y;
        }
    }

    // Cell-relative coordinate for the tile aperture shape mask
    let cell_uv = local_uv;

    // Seeded Randomization of texture content per tile
    let amt = clamp(amount / 100.0, 0.0, 1.0);
    var sample_uv = local_uv;
    if (amt > 0.0) {
        let rnd1 = fx_tile_hash22(cell_id, seed);
        let rnd2 = fx_tile_hash22(cell_id.yx + vec2<f32>(13.37, 73.31), seed + 31.0);

        var q = local_uv - vec2<f32>(0.5, 0.5);
        let rot = (rnd1.x - 0.5) * 6.28318530718 * amt;
        let cos_r = cos(rot);
        let sin_r = sin(rot);
        q = vec2<f32>(q.x * cos_r - q.y * sin_r, q.x * sin_r + q.y * cos_r);

        if (amt >= 0.5 && rnd1.y > 0.5) {
            q.x = -q.x;
        }

        let jitter = (rnd2 - vec2<f32>(0.5)) * amt * 0.5;
        sample_uv = fract(q + vec2<f32>(0.5, 0.5) + jitter);
    }

    // Cell Shape Aperture check
    let q_shape = cell_uv - vec2<f32>(0.5, 0.5);
    if (!fx_tiler_inside_shape(q_shape, cell_shape)) {
        return vec2<f32>(-10.0, -10.0);
    }

    return clamp(sample_uv, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
}"#
    )
}

/// Sine-field warp of uv.
pub fn warp() -> UvFilter {
    uv_filter!(
        "warp",
        r#"fn fx_uv_warp(uv: vec2<f32>, amount: f32, scale: f32) -> vec2<f32> {
    let amp = clamp(amount / 100.0, 0.0, 1.0) * 0.25;
    let f = clamp(scale, 0.1, 10.0) * 6.2831;
    let ox = sin(uv.y * f) * amp;
    let oy = sin(uv.x * f * 1.3 + 1.7) * amp;
    return fract(uv + vec2<f32>(ox, oy));
}"#
    )
}

// ---------------------------------------------------------------------------
// Stock plug-in twins (CPU parity with compositor::fx / raster::stock)
// ---------------------------------------------------------------------------

/// 5-zone lift curve (shadows, darks, mids, lights, highlights in -100..100).
pub fn stock_curves() -> ColorFilter {
    color_filter!(
        "stock_curves",
        r#"fn fx_stock_curves(uv: vec2<f32>, color: vec4<f32>, lifts: vec4<f32>, hi: f32) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    // Chain convention is straight-alpha (see gpu_fx_chain): grade the
    // ORIGINAL channels like the CPU kernel (all zone weights derive
    // from the unmodified sample, then clamp, then re-premultiply on
    // write-back).
    let base = color.rgb;
    let zones = vec4<f32>(0.1, 0.3, 0.5, 0.7);
    var rgb = base;
    rgb += lifts.x / 100.0 * 0.6 * clamp(1.0 - abs(base - vec3<f32>(zones.x)) / vec3<f32>(0.35), vec3<f32>(0.0), vec3<f32>(1.0));
    rgb += lifts.y / 100.0 * 0.6 * clamp(1.0 - abs(base - vec3<f32>(zones.y)) / vec3<f32>(0.35), vec3<f32>(0.0), vec3<f32>(1.0));
    rgb += lifts.z / 100.0 * 0.6 * clamp(1.0 - abs(base - vec3<f32>(zones.z)) / vec3<f32>(0.35), vec3<f32>(0.0), vec3<f32>(1.0));
    rgb += lifts.w / 100.0 * 0.6 * clamp(1.0 - abs(base - vec3<f32>(zones.w)) / vec3<f32>(0.35), vec3<f32>(0.0), vec3<f32>(1.0));
    rgb += hi / 100.0 * 0.6 * clamp(1.0 - abs(base - vec3<f32>(0.9)) / vec3<f32>(0.35), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// CMY color balance with midtone weighting.
pub fn stock_color_balance() -> ColorFilter {
    color_filter!(
        "stock_color_balance",
        r#"fn fx_cb_zone(x: f32) -> vec3<f32> {
    let ws = (1.0 - x) * (1.0 - x);
    let wm = 1.0 - (2.0 * x - 1.0) * (2.0 * x - 1.0);
    let wh = x * x;
    return vec3<f32>(ws, wm, wh);
}
fn fx_stock_color_balance(uv: vec2<f32>, color: vec4<f32>, shadows: vec3<f32>, mids: vec3<f32>, highs: vec3<f32>) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let wr = fx_cb_zone(color.r);
    let wg = fx_cb_zone(color.g);
    let wb = fx_cb_zone(color.b);
    let tr = vec3<f32>(shadows.x, mids.x, highs.x);
    let tg = vec3<f32>(shadows.y, mids.y, highs.y);
    let tb = vec3<f32>(shadows.z, mids.z, highs.z);
    let zero = vec3<f32>(0.0);
    var rgb = clamp(color.rgb + vec3<f32>(dot(tr, wr), dot(tg, wg), dot(tb, wb)) / 100.0 * 0.5, vec3<f32>(0.0), vec3<f32>(1.0));
    rgb.g += (dot(max(-tr, zero), wr) + dot(max(-tb, zero), wb)) * 0.25 / 100.0;
    rgb.b += (dot(max(-tr, zero), wr) + dot(max(-tg, zero), wg)) * 0.25 / 100.0;
    rgb.r += (dot(max(-tg, zero), wg) + dot(max(-tb, zero), wb)) * 0.25 / 100.0;
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Shadows / midtones / highlights lift.
pub fn stock_color_wheels() -> ColorFilter {
    color_filter!(
        "stock_color_wheels",
        r#"fn fx_stock_color_wheels(uv: vec2<f32>, color: vec4<f32>, wheels: vec3<f32>) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let ws = (1.0 - color.rgb) * (1.0 - color.rgb);
    let wm = 1.0 - (2.0 * color.rgb - 1.0) * (2.0 * color.rgb - 1.0);
    let wh = color.rgb * color.rgb;
    let rgb = color.rgb + wheels.x / 100.0 * ws * 0.5 + wheels.y / 100.0 * wm * 0.5 + wheels.z / 100.0 * wh * 0.5;
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Temperature / tint grade.
pub fn stock_temperature_tint() -> ColorFilter {
    color_filter!(
        "stock_temperature_tint",
        r#"fn fx_stock_temperature_tint(uv: vec2<f32>, color: vec4<f32>, temp_tint: vec2<f32>) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let t = temp_tint.x / 100.0;
    let ti = temp_tint.y / 100.0;
    let rgb = vec3<f32>(color.r + t * 0.35 - ti * 0.10, color.g + ti * 0.15, color.b - t * 0.35 - ti * 0.10);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Posterize to N levels.
pub fn stock_posterize() -> ColorFilter {
    color_filter!(
        "stock_posterize",
        r#"fn fx_stock_posterize(uv: vec2<f32>, color: vec4<f32>, levels: f32) -> vec4<f32> {
    let n = clamp(floor(levels), 2.0, 32.0);
    let rgb = floor(color.rgb * (n - 1.0) + 0.5) / (n - 1.0);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Threshold with feather.
pub fn stock_threshold() -> ColorFilter {
    color_filter!(
        "stock_threshold",
        r#"fn fx_stock_threshold(uv: vec2<f32>, color: vec4<f32>, threshold: f32, feather: f32) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let t = clamp(threshold / 100.0, 0.0, 1.0);
    let f = max(feather / 100.0, 0.001);
    let l = dot(color.rgb, vec3<f32>(0.299, 0.587, 0.114));
    var s = clamp((l - t) / f + 0.5, 0.0, 1.0);
    s = s * s * (3.0 - 2.0 * s);
    return vec4<f32>(vec3<f32>(s), color.a);
}"#
    )
}

/// Luminance-difference key.
pub fn stock_difference_key() -> ColorFilter {
    color_filter!(
        "stock_difference_key",
        r#"fn fx_stock_difference_key(uv: vec2<f32>, color: vec4<f32>, key_luma: f32, threshold: f32, feather: f32) -> vec4<f32> {
    let key = clamp(key_luma / 100.0, 0.0, 1.0);
    let th = clamp(threshold / 100.0, 0.0, 1.0);
    let f = max(feather / 100.0, 0.001);
    let d = abs(dot(color.rgb, vec3<f32>(0.299, 0.587, 0.114)) - key);
    var a = 1.0;
    if (d < th) {
        a = 0.0;
    } else {
        a = clamp((d - th) / f, 0.0, 1.0);
    }
    return vec4<f32>(color.rgb, color.a * a);
}"#
    )
}

/// Green spill suppression.
pub fn stock_spill_suppress() -> ColorFilter {
    color_filter!(
        "stock_spill_suppress",
        r#"fn fx_stock_spill_suppress(uv: vec2<f32>, color: vec4<f32>, amount: f32) -> vec4<f32> {
    let a = clamp(amount / 100.0, 0.0, 1.0);
    let cap = (color.r + color.b) * 0.5;
    return vec4<f32>(color.r, mix(color.g, min(color.g, cap), a), color.b, color.a);
}"#
    )
}

/// Warm diagonal light leak (mirrors `k_light_leak`: the leak color is
/// the temperature kernel on orange, screen-blended by the falloff mask;
/// transparent pixels pass through like the CPU skip).
pub fn stock_light_leak() -> ColorFilter {
    color_filter!(
        "stock_light_leak",
        r#"fn fx_stock_light_leak(uv: vec2<f32>, color: vec4<f32>, intensity: f32, hue_shift: f32, position: f32, res: vec2<f32>) -> vec4<f32> {
    let k = clamp(intensity / 100.0, 0.0, 1.0);
    if (k <= 0.001) {
        return color;
    }
    // Pixel-space diagonal falloff like the CPU kernel (uv space would
    // skew the cone on non-square frames).
    let t = clamp(position / 100.0, 0.0, 1.0);
    let p = uv * res;
    let dist = length(vec2<f32>(p.x - res.x * t, p.y + res.y * 0.1));
    let m = pow(clamp(1.0 - dist / length(res) * 1.6, 0.0, 1.0), 1.5) * k;
    // Temperature kernel (tint = 0) on orange (1.0, 0.45, 0.15).
    let tt = hue_shift / 100.0;
    let warm = vec3<f32>(1.0 + tt * 0.35, 0.45, 0.15 - tt * 0.35);
    if (color.a <= 0.0) {
        return vec4<f32>(clamp(warm, vec3<f32>(0.0), vec3<f32>(1.0)), clamp(m, 0.0, 1.0));
    }
    let rgb = vec3<f32>(1.0) - (vec3<f32>(1.0) - color.rgb) * (vec3<f32>(1.0) - clamp(warm, vec3<f32>(0.0), vec3<f32>(1.0)) * m);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Scanlines darkening. Row math follows the CPU kernel's texel-corner
/// convention (`y / size`), so both paths darken the same rows.
pub fn stock_scanlines() -> ColorFilter {
    color_filter!(
        "stock_scanlines",
        r#"fn fx_stock_scanlines(uv: vec2<f32>, color: vec4<f32>, size: f32, intensity: f32, res_y: f32) -> vec4<f32> {
    let row = floor((uv.y * res_y - 0.5) / clamp(size, 1.0, 16.0));
    var m = 1.0;
    if (fract(row * 0.5) > 0.25) {
        m = 1.0 - clamp(intensity / 100.0, 0.0, 1.0) * 0.85;
    }
    return vec4<f32>(color.rgb * m, color.a);
}"#
    )
}

/// Animated film grain (hash per uv cell + time).
pub fn stock_film_grain() -> ColorFilter {
    color_filter!(
        "stock_film_grain",
        r#"fn fx_hash21(p: vec2<f32>, seed: f32) -> f32 {
    let h = fract(sin(dot(p, vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    return h;
}
fn fx_stock_film_grain(uv: vec2<f32>, color: vec4<f32>, amount: f32, size: f32, time: f32) -> vec4<f32> {
    let k = clamp(amount / 100.0, 0.0, 1.0);
    let cell = floor(uv * vec2<f32>(480.0) / max(size, 1.0));
    let n = (fx_hash21(cell, floor(time * 24.0) * 0.913 + 2.0) - 0.5) * k;
    return vec4<f32>(clamp(color.rgb + vec3<f32>(n), vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Static fractal detail blended over content.
pub fn stock_fractal_noise() -> ColorFilter {
    color_filter!(
        "stock_fractal_noise",
        r#"fn fx_vnoise(p: vec2<f32>, seed: f32) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = fract(sin(dot(i, vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    let b = fract(sin(dot(i + vec2<f32>(1.0, 0.0), vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    let c = fract(sin(dot(i + vec2<f32>(0.0, 1.0), vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    let d = fract(sin(dot(i + vec2<f32>(1.0, 1.0), vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}
fn fx_stock_fractal_noise(uv: vec2<f32>, color: vec4<f32>, scale: f32, seed: f32) -> vec4<f32> {
    var v = 0.0;
    var amp = 0.5;
    var p = uv * 8.0 * clamp(scale, 0.1, 10.0);
    for (var i = 0; i < 4; i += 1) {
        v += amp * fx_vnoise(p, seed + f32(i) * 13.7);
        amp *= 0.5;
        p = p * 2.03 + 17.3;
    }
    let m = (clamp(v, 0.0, 1.0) - 0.5) * 0.6;
    return vec4<f32>(clamp(color.rgb + vec3<f32>(m), vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Sparse dust specks.
pub fn stock_dust() -> ColorFilter {
    color_filter!(
        "stock_dust",
        r#"fn fx_stock_dust(uv: vec2<f32>, color: vec4<f32>, amount: f32, size: f32, time: f32) -> vec4<f32> {
    let cell = floor(uv * vec2<f32>(120.0));
    let h = fract(sin(dot(cell, vec2<f32>(12.9898, 78.233)) + floor(time * 24.0) * 0.37) * 43758.5453);
    if (h > 1.0 - clamp(amount / 100.0, 0.0, 1.0) * 0.12) {
        let lp = fract(uv * vec2<f32>(120.0)) - 0.5;
        if (length(lp) * 9.0 < clamp(size, 1.0, 12.0) * 0.5) {
            let v = 0.05;
            return vec4<f32>(vec3<f32>(v), color.a);
        }
    }
    return color;
}"#
    )
}

/// Vertical scratch lines.
pub fn stock_scratches() -> ColorFilter {
    color_filter!(
        "stock_scratches",
        r#"fn fx_stock_scratches(uv: vec2<f32>, color: vec4<f32>, amount: f32, time: f32) -> vec4<f32> {
    let col = floor(uv.x * 480.0);
    let h = fract(sin(col * 12.9898 + floor(time * 24.0) * 0.53) * 43758.5453);
    if (h > 1.0 - clamp(amount / 100.0, 0.0, 1.0) * 0.10) {
        return vec4<f32>(mix(color.rgb, vec3<f32>(0.9), 0.75), color.a);
    }
    return color;
}"#
    )
}

/// Global flicker gain.
pub fn stock_flicker() -> ColorFilter {
    color_filter!(
        "stock_flicker",
        r#"fn fx_stock_flicker(uv: vec2<f32>, color: vec4<f32>, amount: f32, speed: f32, time: f32) -> vec4<f32> {
    let t = time * (0.5 + clamp(speed, 0.0, 100.0) * 2.0 / 100.0);
    let h = fract(sin(floor(t) * 12.9898 + 0.5) * 43758.5453);
    let g = 1.0 + (h - 0.5) * 2.0 * clamp(amount / 100.0, 0.0, 1.0) * 0.6;
    return vec4<f32>(clamp(color.rgb * g, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Dot-screen halftone.
pub fn stock_halftone() -> ColorFilter {
    color_filter!(
        "stock_halftone",
        r#"fn fx_stock_halftone(uv: vec2<f32>, color: vec4<f32>, size: f32, angle: f32, res: vec2<f32>) -> vec4<f32> {
    let l = dot(color.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let a = radians(clamp(angle, 0.0, 90.0));
    let p = uv * res / clamp(size, 2.0, 32.0);
    let pr = vec2<f32>(p.x * cos(a) - p.y * sin(a), p.x * sin(a) + p.y * cos(a));
    let cell = length(fract(pr) - 0.5) * 2.0;
    var dot_v = 0.06;
    if (cell < (1.0 - l) * 1.1) {
        dot_v = 1.0;
    }
    return vec4<f32>(vec3<f32>(dot_v), color.a);
}"#
    )
}

/// Flat color fill.
pub fn stock_solid() -> ColorFilter {
    color_filter!(
        "stock_solid",
        r#"fn fx_stock_solid(uv: vec2<f32>, color: vec4<f32>, fill: vec3<f32>, opacity: f32, fill_alpha: f32) -> vec4<f32> {
    let op = clamp(opacity / 100.0, 0.0, 1.0);
    // Straight-space chain: straight fill + coverage; the write-back
    // re-premultiplies (CPU stores fill * op the same way).
    if (fill_alpha >= 0.5) {
        return vec4<f32>(fill, op);
    }
    // Alpha excluded from the fill: straight color at full opacity inside
    // the existing coverage; the write-back scales RGB by dest alpha.
    return vec4<f32>(fill * op, color.a);
}"#
    )
}

/// Fractal gradient fill between two colors.
pub fn stock_fractal_gen() -> ColorFilter {
    color_filter!(
        "stock_fractal_gen",
        r#"fn fx_sfg_vnoise(p: vec2<f32>, seed: f32) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = fract(sin(dot(i, vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    let b = fract(sin(dot(i + vec2<f32>(1.0, 0.0), vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    let c = fract(sin(dot(i + vec2<f32>(0.0, 1.0), vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    let d = fract(sin(dot(i + vec2<f32>(1.0, 1.0), vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}
fn fx_stock_fractal_gen(uv: vec2<f32>, color: vec4<f32>, col_a: vec3<f32>, col_b: vec3<f32>, scale: f32, seed: f32, opacity: f32) -> vec4<f32> {
    var v = 0.0;
    var amp = 0.5;
    var p = uv * 8.0 * clamp(scale, 0.1, 10.0);
    for (var i = 0; i < 4; i += 1) {
        v += amp * fx_sfg_vnoise(p, seed + f32(i) * 13.7);
        amp *= 0.5;
        p = p * 2.03 + 17.3;
    }
    let n = clamp(v, 0.0, 1.0);
    let op = clamp(opacity / 100.0, 0.0, 1.0);
    return vec4<f32>((col_a + (col_b - col_a) * n) * op, op);
}"#
    )
}

/// Grid lines generator.
pub fn stock_grid() -> ColorFilter {
    color_filter!(
        "stock_grid",
        r#"fn fx_stock_grid(uv: vec2<f32>, color: vec4<f32>, fill: vec3<f32>, size: f32, line: f32, opacity: f32, res: vec2<f32>) -> vec4<f32> {
    // Texel-corner convention (uv * res - 0.5) so cell edges land on the
    // same pixels as the CPU kernel's integer lattice.
    let p = uv * res - vec2<f32>(0.5);
    let sz = clamp(size, 2.0, 256.0);
    let mx = p.x - floor(p.x / sz) * sz;
    let my = p.y - floor(p.y / sz) * sz;
    let fx = min(mx, sz - mx);
    let fy = min(my, sz - my);
    let op = clamp(opacity / 100.0, 0.0, 1.0);
    if (fx < clamp(line, 1.0, 32.0) || fy < clamp(line, 1.0, 32.0)) {
        return vec4<f32>(fill, op);
    }
    return vec4<f32>(0.0, 0.0, 0.0, 0.0);
}"#
    )
}

/// Circle / rect / ring shape generator (mirrors `k_shapes`: pixel-space
/// SDF about the frame center, radius from the frame's min dimension).
pub fn stock_shapes() -> ColorFilter {
    color_filter!(
        "stock_shapes",
        r#"fn fx_stock_shapes(uv: vec2<f32>, color: vec4<f32>, fill: vec3<f32>, shape: f32, size: f32, softness: f32, opacity: f32, res: vec2<f32>) -> vec4<f32> {
    let op = clamp(opacity / 100.0, 0.0, 1.0);
    let r = clamp(size, 0.0, 100.0) / 100.0 * min(res.x, res.y) * 0.5;
    let feather = max(clamp(softness, 0.0, 100.0) / 100.0 * r * 0.5 + 0.5, 0.5);
    // Texel-corner lattice like the CPU kernel's integer pixel coords.
    let p = uv * res - vec2<f32>(0.5) - res * 0.5;
    let ax = abs(p.x);
    let ay = abs(p.y);
    let si = i32(floor(shape + 0.5));
    var d = length(p) - r;
    if (si == 1) {
        d = max(ax, ay) - r;
    } else if (si == 2) {
        d = abs(length(p) - r * 0.6) - r * 0.18;
    }
    let a = clamp((feather - d) / (2.0 * feather), 0.0, 1.0) * op;
    return vec4<f32>(fill, a);
}"#
    )
}

/// Animated plasma palette fill.
pub fn stock_plasma() -> ColorFilter {
    color_filter!(
        "stock_plasma",
        r#"fn fx_pl_noise(p: vec2<f32>, seed: f32) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = fract(sin(dot(i, vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    let b = fract(sin(dot(i + vec2<f32>(1.0, 0.0), vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    let c = fract(sin(dot(i + vec2<f32>(0.0, 1.0), vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    let d = fract(sin(dot(i + vec2<f32>(1.0, 1.0), vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}
fn fx_pl_fbm(p: vec2<f32>, seed: f32) -> f32 {
    var v = 0.0;
    var amp = 0.5;
    var q = p;
    for (var i = 0; i < 4; i += 1) {
        v += amp * fx_pl_noise(q, seed + f32(i) * 13.7);
        amp *= 0.5;
        q = q * 2.03 + 17.3;
    }
    return clamp(v, 0.0, 1.0);
}
fn fx_stock_plasma(uv: vec2<f32>, color: vec4<f32>, col_a: vec3<f32>, col_b: vec3<f32>, scale: f32, time: f32, opacity: f32) -> vec4<f32> {
    let p = uv * 6.0 * clamp(scale, 0.1, 10.0);
    let v = fx_pl_fbm(p + time * 0.1, 1.0) * 0.6 + fx_pl_fbm(p * 1.7 - time * 0.1, 7.0) * 0.4;
    let m = 0.5 + 0.5 * cos(clamp(v, 0.0, 1.0) * 6.2831853);
    let op = clamp(opacity / 100.0, 0.0, 1.0);
    return vec4<f32>((col_a + (col_b - col_a) * m) * op, op);
}"#
    )
}

/// Procedural particle dots (grid-hashed, twinkling).
pub fn stock_particles() -> ColorFilter {
    color_filter!(
        "stock_particles",
        r#"fn fx_stock_particles(uv: vec2<f32>, color: vec4<f32>, fill: vec3<f32>, density: f32, time: f32) -> vec4<f32> {
    let g = vec2<f32>(48.0, 27.0) * clamp(density, 1.0, 10.0) / 10.0;
    let cell = floor(uv * g);
    let h = fract(sin(dot(cell, vec2<f32>(12.9898, 78.233))) * 43758.5453);
    if (h > 0.45) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let c = fract(uv * g) - 0.5;
    let tw = 0.5 + 0.5 * sin(time * 2.0 + h * 40.0);
    let d = length(c);
    let a = clamp((0.35 - d) / 0.35, 0.0, 1.0) * (0.4 + 0.6 * tw);
    return vec4<f32>(fill * a, a);
}"#
    )
}

/// Stock Saber laser beam & energy glow generator.
pub fn stock_saber() -> ColorFilter {
    color_filter!(
        "stock_saber",
        r#"fn fx_saber_vnoise(p: vec2<f32>, seed: f32) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = fract(sin(dot(i, vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    let b = fract(sin(dot(i + vec2<f32>(1.0, 0.0), vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    let c = fract(sin(dot(i + vec2<f32>(0.0, 1.0), vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    let d = fract(sin(dot(i + vec2<f32>(1.0, 1.0), vec2<f32>(12.9898, 78.233)) + seed * 37.719) * 43758.5453);
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fx_stock_saber(
    uv: vec2<f32>,
    color: vec4<f32>,
    core_w: f32,
    glow_w: f32,
    d_amt_norm: f32,
    d_scale: f32,
    d_speed_norm: f32,
    f_amt_norm: f32,
    f_speed_norm: f32,
    evo_in: f32,
    intensity_norm: f32,
    blend_mode: f32,
    core_col: vec3<f32>,
    inner_col: vec3<f32>,
    outer_col: vec3<f32>,
    time_s: f32,
    res: vec2<f32>
) -> vec4<f32> {
    let intensity = intensity_norm;
    if (intensity <= 0.001 || (core_w < 0.05 && glow_w < 0.5)) {
        return color;
    }
    let p_px = uv * res;
    let s = d_scale * 0.03;
    let evo = evo_in + time_s * (0.5 + d_speed_norm * 4.0) * 30.0;

    let nx = (fx_saber_vnoise(p_px * s + vec2<f32>(evo * 0.05, 0.0), evo * 0.01) - 0.5) * d_amt_norm * max(glow_w, 8.0);
    let ny = (fx_saber_vnoise(p_px * s + vec2<f32>(0.0, evo * 0.05), evo * 0.01 + 5.0) - 0.5) * d_amt_norm * max(glow_w, 8.0);

    let p1 = vec2<f32>(res.x * 0.15, res.y * 0.5);
    let p2 = vec2<f32>(res.x * 0.85, res.y * 0.5);
    let seg = p2 - p1;
    let seg_len_sq = max(dot(seg, seg), 0.0001);
    let distorted_p = p_px + vec2<f32>(nx, ny);

    let t = clamp(dot(distorted_p - p1, seg) / seg_len_sq, 0.0, 1.0);
    let closest = p1 + seg * t;
    let dist = length(distorted_p - closest);

    let eff_cw = max(core_w, 1.5);
    let d_core = dist / eff_cw;
    let c = exp(-d_core * d_core * 2.0);

    let eff_gw = max(glow_w, 4.0);
    let d_glow = dist / eff_gw;
    let g = exp(-d_glow * d_glow * 0.5);

    let halo = max(g - c * 0.6, 0.0);
    let fl_wob = sin(time_s * (1.0 + f_speed_norm * 8.0) * 6.0) * 0.5
        + (fx_saber_vnoise(vec2<f32>(time_s * (1.0 + f_speed_norm * 3.0), 0.0), 1.0) - 0.5);
    let fl = max(1.0 + fl_wob * f_amt_norm * 0.6, 0.0);
    let k = max(intensity * fl, 0.0);

    let falloff_t = clamp(halo / max(g, 0.001), 0.0, 1.0);
    let glow_col = mix(inner_col, outer_col, falloff_t);

    let add_rgb = (core_col * c + glow_col * halo) * k;
    let saber_alpha = clamp((c + halo * 0.8) * k, 0.0, 1.0);

    if (blend_mode >= 1.0) {
        let ia = 1.0 / max(color.a, 0.000001);
        let screen_col = vec3<f32>(1.0) - (vec3<f32>(1.0) - color.rgb * ia) * (vec3<f32>(1.0) - clamp(add_rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
        let new_a = clamp(color.a + saber_alpha * (1.0 - color.a), 0.0, 1.0);
        return vec4<f32>(clamp(screen_col, vec3<f32>(0.0), vec3<f32>(1.0)) * new_a, new_a);
    } else {
        let new_rgb = clamp(color.rgb + add_rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        let new_a = clamp(color.a + saber_alpha * (1.0 - color.a * 0.3), 0.0, 1.0);
        return vec4<f32>(new_rgb, new_a);
    }
}"#
    )
}

/// Rectangular crop (transparent outside). Coordinates follow the CPU
/// kernel's texel-corner convention (`x / w`, not the pixel-center uv),
/// so both paths cut the same pixels.
pub fn stock_crop() -> ColorFilter {
    color_filter!(
        "stock_crop",
        r#"fn fx_stock_crop(uv: vec2<f32>, color: vec4<f32>, crop: vec4<f32>, res: vec2<f32>) -> vec4<f32> {
    let p = (uv * res - vec2<f32>(0.5, 0.5)) / res;
    if (p.x < crop.x / 100.0 || p.y < crop.y / 100.0 || p.x > 1.0 - crop.z / 100.0 || p.y > 1.0 - crop.w / 100.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    return color;
}"#
    )
}

/// Block color quantization (mosaic color step).
pub fn stock_mosaic() -> ColorFilter {
    color_filter!(
        "stock_mosaic",
        r#"fn fx_stock_mosaic(uv: vec2<f32>, color: vec4<f32>, levels: f32) -> vec4<f32> {
    let n = clamp(floor(levels), 2.0, 16.0);
    let rgb = floor(color.rgb * (n - 1.0) + 0.5) / (n - 1.0);
    return vec4<f32>(rgb, color.a);
}"#
    )
}

// ---------------------------------------------------------------------------
// Stock UV twins (pre-sample remaps, same math as raster::stock)
// ---------------------------------------------------------------------------

/// Axis mirror about a center fraction.
pub fn stock_mirror() -> UvFilter {
    uv_filter!(
        "stock_mirror",
        r#"fn fx_uv_stock_mirror(uv: vec2<f32>, mode: f32, center: f32) -> vec2<f32> {
    let c = clamp(center / 100.0, 0.0, 1.0);
    var out = uv;
    if (mode < 0.5 || (mode > 1.5 && mode < 2.5)) {
        out.x = 2.0 * c - uv.x;
    }
    if ((mode > 0.5 && mode < 1.5) || mode >= 1.5) {
        out.y = 2.0 * c - uv.y;
    }
    return out;
}"#
    )
}

/// Wrapping repeat (vs mirror tiling).
pub fn stock_repeat() -> UvFilter {
    uv_filter!(
        "stock_repeat",
        r#"fn fx_uv_stock_repeat(uv: vec2<f32>, tiles: vec2<f32>) -> vec2<f32> {
    return fract(uv * max(floor(tiles), vec2<f32>(1.0)));
}"#
    )
}

/// Wrapping offset (fractions of the frame).
pub fn stock_offset() -> UvFilter {
    uv_filter!(
        "stock_offset",
        r#"fn fx_uv_stock_offset(uv: vec2<f32>, shift: vec2<f32>) -> vec2<f32> {
    return fract(uv - shift / 100.0);
}"#
    )
}

/// Sine wave displacement.
pub fn stock_wave() -> UvFilter {
    uv_filter!(
        "stock_wave",
        r#"fn fx_uv_stock_wave(uv: vec2<f32>, amplitude: f32, wavelength: f32, direction: f32, res: vec2<f32>) -> vec2<f32> {
    let rad = radians(direction);
    let d = vec2<f32>(cos(rad), sin(rad));
    let ph = dot(uv * res, d) * 6.2831853 / max(wavelength, 2.0);
    let o = sin(ph) * amplitude / max(res.x, 1.0);
    return uv + vec2<f32>(-d.y * o, d.x * o);
}"#
    )
}

/// Centered ripple rings.
pub fn stock_ripple() -> UvFilter {
    uv_filter!(
        "stock_ripple",
        r#"fn fx_uv_stock_ripple(uv: vec2<f32>, amplitude: f32, wavelength: f32, res: vec2<f32>) -> vec2<f32> {
    let aspect = vec2<f32>(res.x / max(res.y, 1.0), 1.0);
    let p = (uv - 0.5) * aspect;
    let r = max(length(p), 0.0001);
    let off = sin(r * max(res.y, 1.0) * 6.2831853 / max(wavelength, 2.0)) * amplitude / max(res.y, 1.0) * exp(-r * 1.33);
    return uv - (p / r) * off / aspect;
}"#
    )
}

/// Twirl about the center.
pub fn stock_twirl() -> UvFilter {
    uv_filter!(
        "stock_twirl",
        r#"fn fx_uv_stock_twirl(uv: vec2<f32>, angle: f32, radius: f32) -> vec2<f32> {
    let p = uv - 0.5;
    let r = length(p) * 2.0;
    let rmax = clamp(radius / 100.0, 0.02, 1.0);
    if (r > rmax || r < 0.00001) {
        return uv;
    }
    let th = atan(p.y, p.x) + radians(angle) * (1.0 - r / rmax);
    let rn = r;
    return vec2<f32>(0.5) + vec2<f32>(cos(th), sin(th)) * rn * 0.5;
}"#
    )
}

/// Dome bulge (positive) or pinch (negative).
pub fn stock_bulge() -> UvFilter {
    uv_filter!(
        "stock_bulge",
        r#"fn fx_uv_stock_bulge(uv: vec2<f32>, amount: f32, radius: f32) -> vec2<f32> {
    let p = uv - 0.5;
    let r = length(p) * 2.0;
    let rmax = clamp(radius / 100.0, 0.02, 1.0);
    if (r > rmax || r < 0.00001) {
        return uv;
    }
    let t = r / rmax;
    let rn = (t + amount / 100.0 * (1.0 - t * t) * 0.35 * (1.0 - t)) * rmax;
    return vec2<f32>(0.5) + (p / max(r, 0.00001)) * rn * 0.5;
}"#
    )
}

/// Spherical lens profile.
pub fn stock_spherize() -> UvFilter {
    uv_filter!(
        "stock_spherize",
        r#"fn fx_uv_stock_spherize(uv: vec2<f32>, amount: f32, radius: f32) -> vec2<f32> {
    let p = uv - 0.5;
    let r = length(p) * 2.0;
    let rmax = clamp(radius / 100.0, 0.02, 1.0);
    if (r > rmax || r < 0.00001) {
        return uv;
    }
    let t = r / rmax;
    let rn = t * (1.0 - amount / 100.0 * 0.45 * (1.0 - t * t)) * rmax;
    return vec2<f32>(0.5) + (p / max(r, 0.00001)) * rn * 0.5;
}"#
    )
}

/// Barrel / pincushion lens distortion with zoom.
pub fn stock_lens_distortion() -> UvFilter {
    uv_filter!(
        "stock_lens_distortion",
        r#"fn fx_uv_stock_lens_distortion(uv: vec2<f32>, amount: f32, zoom: f32) -> vec2<f32> {
    let p = uv - 0.5;
    let r2 = dot(p, p) * 4.0;
    let s = 1.0 / max(1.0 + amount / 100.0 * r2, 0.2) / max(zoom / 100.0, 0.5);
    return vec2<f32>(0.5) + p * s;
}"#
    )
}

/// Block downsample coordinates.
pub fn stock_pixelate() -> UvFilter {
    uv_filter!(
        "stock_pixelate",
        r#"fn fx_uv_stock_pixelate(uv: vec2<f32>, size: f32, res: vec2<f32>) -> vec2<f32> {
    let cell = max(size, 1.0) / res;
    return (floor(uv / cell) + 0.5) * cell;
}"#
    )
}

/// Projective corner pin (unit quad corners as separate vecs).
pub fn stock_corner_pin() -> UvFilter {
    uv_filter!(
        "stock_corner_pin",
        r#"fn fx_uv_stock_corner_pin(uv: vec2<f32>, ul: vec2<f32>, ur: vec2<f32>, lr: vec2<f32>, ll: vec2<f32>) -> vec2<f32> {
    // Bilinear patch through the pinned quad (stable for moderate pins).
    let top = mix(ul, ur, uv.x);
    let bot = mix(ll, lr, uv.x);
    return mix(top, bot, uv.y);
}"#
    )
}

/// Sinusoidal grid warp.
pub fn stock_mesh_warp() -> UvFilter {
    uv_filter!(
        "stock_mesh_warp",
        r#"fn fx_uv_stock_mesh_warp(uv: vec2<f32>, warp: f32, ripple: f32) -> vec2<f32> {
    let jx = (fract(sin(dot(floor(uv * 4.0), vec2<f32>(12.9898, 78.233))) * 43758.5453) - 0.5) * warp * 0.02;
    let jy = (fract(sin(dot(floor(uv * 4.0), vec2<f32>(39.346, 11.135))) * 24634.6345) - 0.5) * warp * 0.02;
    let rx = sin(uv.x * 6.2831853 * 2.5) * cos(uv.y * 6.2831853 * 2.5) * ripple * 0.02;
    let ry = sin(uv.y * 6.2831853 * 2.5) * cos(uv.x * 6.2831853 * 2.5) * ripple * 0.02;
    return uv - vec2<f32>(jx + rx, jy + ry);
}"#
    )
}

/// Bilinear-exact CPU-style resample of the mesh warp UV field.
pub fn stock_mesh_warp_resample() -> ColorFilter {
    ColorFilter {
        id: "stock_mesh_warp_resample",
        wgsl: concat!(
            r#"fn fx_uv_stock_mesh_warp(uv: vec2<f32>, warp: f32, ripple: f32) -> vec2<f32> {
    let jx = (fract(sin(dot(floor(uv * 4.0), vec2<f32>(12.9898, 78.233))) * 43758.5453) - 0.5) * warp * 0.02;
    let jy = (fract(sin(dot(floor(uv * 4.0), vec2<f32>(39.346, 11.135))) * 24634.6345) - 0.5) * warp * 0.02;
    let rx = sin(uv.x * 6.2831853 * 2.5) * cos(uv.y * 6.2831853 * 2.5) * ripple * 0.02;
    let ry = sin(uv.y * 6.2831853 * 2.5) * cos(uv.x * 6.2831853 * 2.5) * ripple * 0.02;
    return uv - vec2<f32>(jx + rx, jy + ry);
}"#,
            r#"
fn fx_stock_mesh_warp_c(uv: vec2<f32>, color: vec4<f32>, density: f32, warp: f32, ripple: f32, res: vec2<f32>) -> vec4<f32> {
    _ = density;
    return fx_sample_cpu(fx_uv_stock_mesh_warp(uv, warp, ripple), res);
}"#,
        ),
    }
}

/// Zoom-about-center reframe with offset.
pub fn stock_reframe() -> UvFilter {
    uv_filter!(
        "stock_reframe",
        r#"fn fx_uv_stock_reframe(uv: vec2<f32>, scale: f32, offset: vec2<f32>) -> vec2<f32> {
    let c = vec2<f32>(0.5) + offset / 100.0 * 0.5;
    return c + (uv - 0.5) / max(scale / 100.0, 0.1);
}"#
    )
}

/// Parametric liquify push + twirl about a center.
pub fn stock_liquify() -> UvFilter {
    uv_filter!(
        "stock_liquify",
        r#"fn fx_uv_stock_liquify(uv: vec2<f32>, center: vec2<f32>, radius: f32, strength: f32, twirl: f32) -> vec2<f32> {
    let c = vec2<f32>(0.5) + center / 100.0 * 0.5;
    let p = uv - c;
    let r = length(p);
    let rmax = clamp(radius / 100.0, 0.02, 1.0) * 0.5;
    if (r > rmax || r < 0.00001) {
        return uv;
    }
    let fall = 1.0 - r / rmax;
    let push = strength / 100.0 * fall * fall * 0.2;
    let th = atan(p.y, p.x) + radians(twirl) * fall;
    let nr = max(r - push, 0.0);
    return c + vec2<f32>(cos(th), sin(th)) * nr;
}"#
    )
}

// ---------------------------------------------------------------------------
// Resampling twins (parity-audited live path).
//
// The pure `UvFilter` remaps above cannot reproduce the CPU rasterizer:
// `FloatBuf::sample` is bilinear over transparent-outside pixels in
// integer pixel space, while a pre-sample uv remap inherits the pass
// sampler (clamp-to-edge) and cannot kill alpha per pixel. These twins
// therefore sample explicitly: pixel-space remap (verbatim CPU math,
// `X = uv * res - 0.5` recovers the integer coords the CPU closures see)
// plus `fx_sample_cpu`, an exact port of `FloatBuf::sample` (premultiplied
// mix, transparent outside, straight-alpha out to match chain textures).
// Each source inlines the helper via `concat!` so it stays self-contained.
// They live outside `all_color_filters` (which must parse standalone) and
// are validated composed with the pass bindings instead.
// ---------------------------------------------------------------------------

/// Exact `FloatBuf::sample` port: bilinear over transparent-outside texels
/// (premultiplied mix), straight-alpha out. Inlined into every resampling
/// twin below via `concat!`.
pub const FX_RESAMPLE_WGSL: &str = r#"
fn fx_fetch_pm(px: vec2<i32>, res: vec2<i32>) -> vec4<f32> {
    if (px.x < 0 || px.y < 0 || px.x >= res.x || px.y >= res.y) {
        return vec4<f32>(0.0);
    }
    let t = textureLoad(src_tex, px, 0);
    return vec4<f32>(t.rgb * t.a, t.a);
}
fn fx_sample_cpu(s: vec2<f32>, res: vec2<f32>) -> vec4<f32> {
    let x0 = floor(s.x);
    let y0 = floor(s.y);
    let fx = clamp(s.x - x0, 0.0, 1.0);
    let fy = clamp(s.y - y0, 0.0, 1.0);
    let ri = vec2<i32>(i32(res.x), i32(res.y));
    let a = fx_fetch_pm(vec2<i32>(i32(x0), i32(y0)), ri);
    let b = fx_fetch_pm(vec2<i32>(i32(x0) + 1, i32(y0)), ri);
    let c = fx_fetch_pm(vec2<i32>(i32(x0), i32(y0) + 1), ri);
    let d = fx_fetch_pm(vec2<i32>(i32(x0) + 1, i32(y0) + 1), ri);
    let m = mix(mix(a, b, fx), mix(c, d, fx), fy);
    if (m.a <= 0.0) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(m.rgb / m.a, m.a);
}
fn fx_sample_cpu_pm(s: vec2<f32>, res: vec2<f32>) -> vec4<f32> {
    let x0 = floor(s.x);
    let y0 = floor(s.y);
    let fx = clamp(s.x - x0, 0.0, 1.0);
    let fy = clamp(s.y - y0, 0.0, 1.0);
    let ri = vec2<i32>(i32(res.x), i32(res.y));
    let a = fx_fetch_pm(vec2<i32>(i32(x0), i32(y0)), ri);
    let b = fx_fetch_pm(vec2<i32>(i32(x0) + 1, i32(y0)), ri);
    let c = fx_fetch_pm(vec2<i32>(i32(x0), i32(y0) + 1), ri);
    let d = fx_fetch_pm(vec2<i32>(i32(x0) + 1, i32(y0) + 1), ri);
    return mix(mix(a, b, fx), mix(c, d, fx), fy);
}
fn fx_sobel_lum(px: vec2<i32>, res: vec2<i32>) -> f32 {
    let cx = clamp(px.x, 0, res.x - 1);
    let cy = clamp(px.y, 0, res.y - 1);
    let t = textureLoad(src_tex, vec2<i32>(cx, cy), 0);
    let a = max(t.a, 0.000001);
    return dot(t.rgb / a, vec3<f32>(0.299, 0.587, 0.114));
}
fn fx_sobel_mag(X: vec2<f32>, res: vec2<f32>) -> f32 {
    // X is integer-valued (pixel space); round (not floor): uv
    // interpolation on non-power-of-two widths lands within 1e-4 and
    // floor would pick the wrong texel half the time.
    let ix = i32(floor(X.x + 0.5));
    let iy = i32(floor(X.y + 0.5));
    let ri = vec2<i32>(i32(res.x), i32(res.y));
    let l00 = fx_sobel_lum(vec2<i32>(ix - 1, iy - 1), ri);
    let l10 = fx_sobel_lum(vec2<i32>(ix, iy - 1), ri);
    let l20 = fx_sobel_lum(vec2<i32>(ix + 1, iy - 1), ri);
    let l01 = fx_sobel_lum(vec2<i32>(ix - 1, iy), ri);
    let l21 = fx_sobel_lum(vec2<i32>(ix + 1, iy), ri);
    let l02 = fx_sobel_lum(vec2<i32>(ix - 1, iy + 1), ri);
    let l12 = fx_sobel_lum(vec2<i32>(ix, iy + 1), ri);
    let l22 = fx_sobel_lum(vec2<i32>(ix + 1, iy + 1), ri);
    let gx = -l00 - 2.0 * l01 - l02 + l20 + 2.0 * l21 + l22;
    let gy = -l00 - 2.0 * l10 - l20 + l02 + 2.0 * l12 + l22;
    return clamp(sqrt(gx * gx + gy * gy) * 0.35, 0.0, 1.0);
}
"#;

/// Luminance-driven displacement (mirrors `apply_displacement`): forward
/// shift by `(lum - 0.5) * max`, transparent pixels untouched.
pub fn displacement_resample() -> ColorFilter {
    color_filter!(
        "displacement_resample",
        r#"fn fx_displacement_c(uv: vec2<f32>, color: vec4<f32>, max_h: f32, max_v: f32, res: vec2<f32>) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let lum = dot(color.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let X = uv * res - vec2<f32>(0.5);
    let s = X - vec2<f32>((lum - 0.5) * max_h, (lum - 0.5) * max_v);
    return fx_sample_cpu(s, res);
}"#
    )
}

/// Sine-field warp, wave part only (mirrors the `Warp` rasterizer with
/// identity pins): integer-truncated offsets, clamped edges. The engine
/// declines pinned warps to the CPU mesh path.
pub fn warp_wave() -> ColorFilter {
    color_filter!(
        "warp_wave",
        r#"fn fx_warp_wave_c(uv: vec2<f32>, color: vec4<f32>, amount: f32, scale: f32, res: vec2<f32>) -> vec4<f32> {
    let X = uv * res - vec2<f32>(0.5);
    let m = min(res.x, res.y);
    let amp = amount / 100.0 * m * 0.25;
    let f = clamp(scale, 0.1, 10.0) * 0.05;
    let ox = trunc(sin(X.y * f) * amp);
    let oy = trunc(sin(X.x * f * 1.3 + 1.7) * amp);
    let s = clamp(X + vec2<f32>(ox, oy), vec2<f32>(0.0), res - vec2<f32>(1.0));
    return fx_sample_cpu(s, res);
}"#
    )
}

/// Bloom highlight lift (mirrors `process_color::Bloom`): the evaluated
/// chain semantic is a per-pixel lift curve, not a spatial blur.
pub fn bloom_lift() -> ColorFilter {
    color_filter!(
        "bloom_lift",
        r#"fn fx_bloom_lift(uv: vec2<f32>, color: vec4<f32>, intensity: f32) -> vec4<f32> {
    let k = clamp(intensity / 100.0, 0.0, 1.0);
    let rgb = clamp(color.rgb + color.rgb * color.rgb * k, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, color.a);
}"#
    )
}

/// Stock chromatic aberration (mirrors `k_chromatic`). The CPU stores
/// shifted-sample premultiplied rgb under the CENTER alpha (no
/// unpremultiply), so this samples premultiplied and divides by the
/// center alpha instead of using the straight-out sampler.
pub fn stock_chromatic_resample() -> ColorFilter {
    color_filter!(
        "stock_chromatic_resample",
        r#"fn fx_stock_chromatic_c(uv: vec2<f32>, color: vec4<f32>, amount: f32, angle: f32, res: vec2<f32>) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let rad = radians(angle);
    let d = vec2<f32>(cos(rad), sin(rad));
    let ex = abs(X.x - res.x * 0.5) / res.x * 2.0;
    let ey = abs(X.y - res.y * 0.5) / res.y * 2.0;
    let e = (ex + ey) * 0.5;
    let o = amount * 0.15 * (0.25 + e);
    let ia = 1.0 / max(color.a, 0.000001);
    let r = fx_sample_cpu_pm(X + d * o, res);
    let b = fx_sample_cpu_pm(X - d * o, res);
    return vec4<f32>(r.r * ia, color.g, b.b * ia, color.a);
}"#
    )
}

/// Stock RGB split (mirrors `k_rgb_split`): same premultiplied-under-
/// center-alpha convention as chromatic aberration.
pub fn stock_rgb_split_resample() -> ColorFilter {
    color_filter!(
        "stock_rgb_split_resample",
        r#"fn fx_stock_rgb_split_c(uv: vec2<f32>, color: vec4<f32>, amount: f32, angle: f32, res: vec2<f32>) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let rad = radians(angle);
    let d = vec2<f32>(cos(rad), sin(rad));
    let ia = 1.0 / max(color.a, 0.000001);
    let r = fx_sample_cpu_pm(X + d * amount, res);
    let b = fx_sample_cpu_pm(X - d * amount, res);
    return vec4<f32>(r.r * ia, color.g, b.b * ia, color.a);
}"#
    )
}

/// Stock emboss (mirrors `k_emboss`).
pub fn stock_emboss_resample() -> ColorFilter {
    color_filter!(
        "stock_emboss_resample",
        r#"fn fx_stock_emboss_c(uv: vec2<f32>, color: vec4<f32>, strength: f32, angle: f32, res: vec2<f32>) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let rad = radians(angle);
    let d = vec2<f32>(cos(rad), sin(rad));
    let s = strength / 100.0;
    let l1 = dot(fx_sample_cpu(X + d, res).rgb, vec3<f32>(0.299, 0.587, 0.114));
    let l2 = dot(fx_sample_cpu(X - d, res).rgb, vec3<f32>(0.299, 0.587, 0.114));
    let v = clamp(0.5 + (l1 - l2) * s * 2.0, 0.0, 1.0);
    return vec4<f32>(vec3<f32>(v), color.a);
}"#
    )
}

/// Stock edge detect (mirrors `k_edge`).
pub fn stock_edge_resample() -> ColorFilter {
    color_filter!(
        "stock_edge_resample",
        r#"fn fx_stock_edge_c(uv: vec2<f32>, color: vec4<f32>, threshold: f32, invert: f32, res: vec2<f32>) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    var e = fx_sobel_mag(X, res);
    e = clamp((e - threshold / 100.0) / 0.15, 0.0, 1.0);
    let inv = invert / 100.0;
    e = e * (1.0 - inv) + (1.0 - e) * inv;
    return vec4<f32>(vec3<f32>(e), color.a);
}"#
    )
}

/// Stock cartoon (mirrors `k_cartoon`).
pub fn stock_cartoon_resample() -> ColorFilter {
    color_filter!(
        "stock_cartoon_resample",
        r#"fn fx_stock_cartoon_c(uv: vec2<f32>, color: vec4<f32>, levels: f32, edge: f32, res: vec2<f32>) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let n = clamp(floor(levels + 0.5), 2.0, 8.0);
    let q = clamp(floor(color.rgb * (n - 1.0) + vec3<f32>(0.5)) / (n - 1.0), vec3<f32>(0.0), vec3<f32>(1.0));
    let e = fx_sobel_mag(X, res);
    let ink = 1.0 - clamp(e * (0.5 + edge / 100.0 * 2.0), 0.0, 1.0);
    return vec4<f32>(q * ink, color.a);
}"#
    )
}

/// Stock halftone, CPU-exact coordinates (mirrors `k_halftone`).
pub fn stock_halftone_resample() -> ColorFilter {
    color_filter!(
        "stock_halftone_resample",
        r#"fn fx_stock_halftone_c(uv: vec2<f32>, color: vec4<f32>, size: f32, angle: f32, res: vec2<f32>) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let l = dot(color.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let a = radians(angle);
    let n = clamp(size, 2.0, 32.0);
    let X = uv * res - vec2<f32>(0.5);
    let u = (X.x * cos(a) - X.y * sin(a)) / n;
    let v = (X.x * sin(a) + X.y * cos(a)) / n;
    let cell = length(vec2<f32>(u - floor(u) - 0.5, v - floor(v) - 0.5)) * 2.0;
    var dot_v = 0.06;
    if (cell < (1.0 - l) * 1.1) {
        dot_v = 1.0;
    }
    return vec4<f32>(vec3<f32>(dot_v), color.a);
}"#
    )
}

/// Cel shading: luminance tone bands plus inked Sobel edges (mirrors
/// `apply_cel_shade`).
pub fn cel_shade_resample() -> ColorFilter {
    color_filter!(
        "cel_shade_resample",
        r#"fn fx_cel_shade(uv: vec2<f32>, color: vec4<f32>, levels: f32, edge: f32, hi_int: f32, sh_int: f32, hi_tint: vec3<f32>, hi_amt: f32, sh_tint: vec3<f32>, sh_amt: f32, res: vec2<f32>) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let lum = dot(color.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let n = clamp(floor(levels + 0.5), 2.0, 8.0);
    let band = floor(lum * (n - 1.0) + 0.5) / (n - 1.0);
    let floor_v = 0.3 * clamp(sh_int / 100.0, 0.0, 1.0);
    let gain = clamp(hi_int / 100.0, 0.0, 2.0);
    let shade = floor_v + (gain - floor_v) * band;
    var rgb = color.rgb * shade;
    rgb = mix(rgb, hi_tint, clamp(hi_amt / 100.0, 0.0, 1.0) * band);
    rgb = mix(rgb, sh_tint, clamp(sh_amt / 100.0, 0.0, 1.0) * (1.0 - band));
    let e = fx_sobel_mag(X, res);
    let ink = 1.0 - clamp(e * edge / 100.0 * 2.0, 0.0, 1.0);
    return vec4<f32>(clamp(rgb * ink, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// 3-way match grade (mirrors `apply_match_grade`): shift each pixel's
/// luma zones from source averages toward reference averages.
/// `mode` 0 = full RGB (Match Color), 1 = luminance only (Match Light).
pub fn match_grade_resample() -> ColorFilter {
    color_filter!(
        "match_grade_resample",
        r#"fn fx_match_luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}
fn fx_match_ss(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
fn fx_match_grade(uv: vec2<f32>, color: vec4<f32>, amount: f32, ref_s: vec3<f32>, ref_m: vec3<f32>, ref_h: vec3<f32>, src_s: vec3<f32>, src_m: vec3<f32>, src_h: vec3<f32>, mode: f32) -> vec4<f32> {
    let k = clamp(amount / 100.0, 0.0, 1.0);
    if (k <= 0.0 || color.a <= 0.0) {
        return color;
    }
    let l = fx_match_luma(color.rgb);
    let ws = 1.0 - fx_match_ss(0.25, 0.45, l);
    let wh = fx_match_ss(0.55, 0.75, l);
    let wm = max(1.0 - ws - wh, 0.0);
    let dz_s = ref_s - src_s;
    let dz_m = ref_m - src_m;
    let dz_h = ref_h - src_h;
    var rgb = color.rgb;
    if (mode < 0.5) {
        let dr = (ws * dz_s.r + wm * dz_m.r + wh * dz_h.r) * k;
        let dg = (ws * dz_s.g + wm * dz_m.g + wh * dz_h.g) * k;
        let db = (ws * dz_s.b + wm * dz_m.b + wh * dz_h.b) * k;
        rgb = rgb + vec3<f32>(dr, dg, db);
    } else {
        let dl = ws * fx_match_luma(dz_s) + wm * fx_match_luma(dz_m) + wh * fx_match_luma(dz_h);
        rgb = rgb + vec3<f32>(dl * k);
    }
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Inner glow: inward tent-blur of the alpha holes (mirrors
/// `apply_inner_glow`). Fixed 5x5 taps with size-scaled offsets, so the
/// twin agrees with the CPU kernel exactly.
pub fn inner_glow_resample() -> ColorFilter {
    color_filter!(
        "inner_glow_resample",
        r#"fn fx_inner_hole(px: vec2<i32>, res: vec2<i32>) -> f32 {
    // Outside the pixmap is transparent (hole = 1): full-bleed layers
    // get a contour instead of a clamped-away edge.
    if (px.x < 0 || px.y < 0 || px.x >= res.x || px.y >= res.y) {
        return 1.0;
    }
    return 1.0 - textureLoad(src_tex, px, 0).a;
}
fn fx_glow_mix(base: vec3<f32>, glow: vec3<f32>, g: f32, blend: f32) -> vec3<f32> {
    var bc = glow;
    if (blend > 2.5) {
        bc = base * glow;
    } else if (blend > 1.5) {
        bc = clamp(base + glow, vec3<f32>(0.0), vec3<f32>(1.0));
    } else if (blend > 0.5) {
        bc = vec3<f32>(1.0) - (vec3<f32>(1.0) - base) * (vec3<f32>(1.0) - glow);
    }
    return mix(base, bc, clamp(g, 0.0, 1.0));
}
fn fx_inner_glow(uv: vec2<f32>, color: vec4<f32>, size: f32, intensity: f32, glow: vec3<f32>, blend: f32, res: vec2<f32>) -> vec4<f32> {
    let k = clamp(intensity / 100.0, 0.0, 1.0);
    if (k <= 0.0 || color.a <= 0.0) {
        return color;
    }
    let r = clamp(size, 0.0, 100.0) / 100.0 * min(res.x, res.y) * 0.25;
    let X = uv * res - vec2<f32>(0.5);
    let ri = vec2<i32>(i32(res.x), i32(res.y));
    // Tent 1-2-4-2-1 by index arithmetic (no arrays: dynamic indexing
    // crashes some D3D drivers at pipeline creation).
    var acc = 0.0;
    for (var i = -2; i <= 2; i++) {
        var wi = 1.0;
        if (abs(i) == 1) { wi = 2.0; }
        if (i == 0) { wi = 4.0; }
        for (var j = -2; j <= 2; j++) {
            var wj = 1.0;
            if (abs(j) == 1) { wj = 2.0; }
            if (j == 0) { wj = 4.0; }
            let sx = i32(floor(X.x + f32(j) * r * 0.5 + 0.5));
            let sy = i32(floor(X.y + f32(i) * r * 0.5 + 0.5));
            acc = acc + wi * wj * fx_inner_hole(vec2<i32>(sx, sy), ri);
        }
    }
    let g = acc / 144.0 * k;
    return vec4<f32>(fx_glow_mix(color.rgb, glow, g, blend), color.a);
}"#
    )
}

/// Inner shadow: shifted inward tent-blur of the alpha holes (mirrors
/// `apply_inner_shadow`). Same 5x5 taps as inner glow with a shifted centre
/// and a smoothness mix toward a smoothstep falloff.
pub fn inner_shadow_resample() -> ColorFilter {
    color_filter!(
        "inner_shadow_resample",
        r#"fn fx_shadow_hole(px: vec2<i32>, res: vec2<i32>) -> f32 {
    if (px.x < 0 || px.y < 0 || px.x >= res.x || px.y >= res.y) {
        return 1.0;
    }
    return 1.0 - textureLoad(src_tex, px, 0).a;
}
fn fx_glow_mix_shadow(base: vec3<f32>, glow: vec3<f32>, g: f32, blend: f32) -> vec3<f32> {
    var bc = glow;
    if (blend > 2.5) {
        bc = base * glow;
    } else if (blend > 1.5) {
        bc = clamp(base + glow, vec3<f32>(0.0), vec3<f32>(1.0));
    } else if (blend > 0.5) {
        bc = vec3<f32>(1.0) - (vec3<f32>(1.0) - base) * (vec3<f32>(1.0) - glow);
    }
    return mix(base, bc, clamp(g, 0.0, 1.0));
}
fn fx_inner_shadow(uv: vec2<f32>, color: vec4<f32>, distance: f32, angle: f32, size: f32, smoothness: f32, intensity: f32, shadow: vec3<f32>, blend: f32, res: vec2<f32>) -> vec4<f32> {
    let k = clamp(intensity / 100.0, 0.0, 1.0);
    if (k <= 0.0 || color.a <= 0.0) {
        return color;
    }
    let min_side = min(res.x, res.y);
    let shift = clamp(distance, 0.0, 100.0) / 100.0 * min_side * 0.25;
    let rad = radians(angle);
    let dx = shift * cos(rad);
    let dy = shift * sin(rad);
    let r = clamp(size, 0.0, 100.0) / 100.0 * min_side * 0.25;
    let sm = clamp(smoothness / 100.0, 0.0, 1.0);
    let X = uv * res - vec2<f32>(0.5);
    let ri = vec2<i32>(i32(res.x), i32(res.y));
    // Tent 1-2-4-2-1 by index arithmetic (no arrays: dynamic indexing
    // crashes some D3D drivers at pipeline creation).
    var acc = 0.0;
    for (var i = -2; i <= 2; i++) {
        var wi = 1.0;
        if (abs(i) == 1) { wi = 2.0; }
        if (i == 0) { wi = 4.0; }
        for (var j = -2; j <= 2; j++) {
            var wj = 1.0;
            if (abs(j) == 1) { wj = 2.0; }
            if (j == 0) { wj = 4.0; }
            let sx = i32(floor(X.x - dx + f32(j) * r * 0.5 + 0.5));
            let sy = i32(floor(X.y - dy + f32(i) * r * 0.5 + 0.5));
            acc = acc + wi * wj * fx_shadow_hole(vec2<i32>(sx, sy), ri);
        }
    }
    let g0 = acc / 144.0 * k;
    let eased = g0 * g0 * (3.0 - 2.0 * g0);
    let g = mix(g0, eased, sm);
    return vec4<f32>(fx_glow_mix_shadow(color.rgb, shadow, g, blend), color.a);
}"#
    )
}

/// Ordered dither: posterize + Bayer threshold (mirrors `apply_dither`).
/// Deterministic point filter; pixel grid comes from RES.
pub fn dither_filter() -> ColorFilter {
    color_filter!(
        "dither_filter",
        r#"fn fx_dither_q(c: f32, n: f32, t: f32) -> f32 {
    let v = c * (n - 1.0);
    let i = floor(v);
    let step = select(0.0, 1.0, v - i > t);
    return clamp((i + step) / (n - 1.0), 0.0, 1.0);
}
fn fx_dither(uv: vec2<f32>, color: vec4<f32>, amount: f32, levels: f32, res: vec2<f32>) -> vec4<f32> {
    let k = clamp(amount / 100.0, 0.0, 1.0);
    if (k <= 0.0 || color.a <= 0.0) {
        return color;
    }
    let n = clamp(floor(levels + 0.5), 2.0, 32.0);
    let X = uv * res - vec2<f32>(0.5);
    let xi = i32(floor(X.x + 0.5));
    let yi = i32(floor(X.y + 0.5));
    let bx = xi - (xi / 4) * 4;
    let by = yi - (yi / 4) * 4;
    // Bayer rows by branch (no arrays: dynamic indexing crashes some
    // D3D drivers at pipeline creation).
    var row = vec4<f32>(0.0, 8.0, 2.0, 10.0);
    if (by == 1) { row = vec4<f32>(12.0, 4.0, 14.0, 6.0); }
    if (by == 2) { row = vec4<f32>(3.0, 11.0, 1.0, 9.0); }
    if (by == 3) { row = vec4<f32>(15.0, 7.0, 13.0, 5.0); }
    var bayer = row.x;
    if (bx == 1) { bayer = row.y; }
    if (bx == 2) { bayer = row.z; }
    if (bx == 3) { bayer = row.w; }
    let t = (bayer + 0.5) / 16.0;
    let qr = fx_dither_q(color.r, n, t);
    let qg = fx_dither_q(color.g, n, t);
    let qb = fx_dither_q(color.b, n, t);
    let out = color.rgb + (vec3<f32>(qr, qg, qb) - color.rgb) * k;
    return vec4<f32>(out, color.a);
}"#
    )
}

/// Stylized rim light on the alpha contour (mirrors `apply_rim_light`).
/// `mode` 0 = directional (screen-space `direction` degrees), 1 = full.
pub fn rim_light_resample() -> ColorFilter {
    color_filter!(
        "rim_light_resample",
        r#"fn fx_rim_alpha(px: vec2<i32>, res: vec2<i32>) -> f32 {
    if (px.x < 0 || px.y < 0 || px.x >= res.x || px.y >= res.y) {
        return 0.0;
    }
    return textureLoad(src_tex, px, 0).a;
}
fn fx_rim_ss(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
fn fx_rim_hole(px: vec2<i32>, res: vec2<i32>) -> f32 {
    if (px.x < 0 || px.y < 0 || px.x >= res.x || px.y >= res.y) {
        return 1.0;
    }
    return 1.0 - textureLoad(src_tex, px, 0).a;
}
fn fx_glow_mix_rim(base: vec3<f32>, glow: vec3<f32>, g: f32, blend: f32) -> vec3<f32> {
    var bc = glow;
    if (blend > 2.5) {
        bc = base * glow;
    } else if (blend > 1.5) {
        bc = clamp(base + glow, vec3<f32>(0.0), vec3<f32>(1.0));
    } else if (blend > 0.5) {
        bc = vec3<f32>(1.0) - (vec3<f32>(1.0) - base) * (vec3<f32>(1.0) - glow);
    }
    return mix(base, bc, clamp(g, 0.0, 1.0));
}
fn fx_rim_light(uv: vec2<f32>, color: vec4<f32>, mode: f32, direction: f32, width: f32, rim: vec3<f32>, intensity: f32, blend: f32, res: vec2<f32>) -> vec4<f32> {
    let k = clamp(intensity / 100.0, 0.0, 1.0);
    if (k <= 0.0 || color.a <= 0.0) {
        return color;
    }
    let r = clamp(width, 0.0, 100.0) / 100.0 * 32.0;
    let rad = radians(direction);
    let L = vec2<f32>(cos(rad), sin(rad));
    let X = uv * res - vec2<f32>(0.5);
    let xi = i32(floor(X.x + 0.5));
    let yi = i32(floor(X.y + 0.5));
    let ri = vec2<i32>(i32(res.x), i32(res.y));
    // Band straddling the contour from the tent-blurred holes: peaks
    // at the edge, widens with r. Same taps/order as the CPU kernel.
    var acc = 0.0;
    for (var i = -2; i <= 2; i++) {
        var wi = 1.0;
        if (abs(i) == 1) { wi = 2.0; }
        if (i == 0) { wi = 4.0; }
        for (var j = -2; j <= 2; j++) {
            var wj = 1.0;
            if (abs(j) == 1) { wj = 2.0; }
            if (j == 0) { wj = 4.0; }
            let sx = i32(floor(X.x + f32(j) * r * 0.5 + 0.5));
            let sy = i32(floor(X.y + f32(i) * r * 0.5 + 0.5));
            acc = acc + wi * wj * fx_rim_hole(vec2<i32>(sx, sy), ri);
        }
    }
    let g = acc / 144.0;
    let band = fx_rim_ss(0.03, 0.3, g) * (1.0 - fx_rim_ss(0.3, 0.6, g));
    if (band <= 0.001) {
        return color;
    }
    let gx = -fx_rim_alpha(vec2<i32>(xi - 1, yi - 1), ri) - 2.0 * fx_rim_alpha(vec2<i32>(xi - 1, yi), ri) - fx_rim_alpha(vec2<i32>(xi - 1, yi + 1), ri) + fx_rim_alpha(vec2<i32>(xi + 1, yi - 1), ri) + 2.0 * fx_rim_alpha(vec2<i32>(xi + 1, yi), ri) + fx_rim_alpha(vec2<i32>(xi + 1, yi + 1), ri);
    let gy = -fx_rim_alpha(vec2<i32>(xi - 1, yi - 1), ri) - 2.0 * fx_rim_alpha(vec2<i32>(xi, yi - 1), ri) - fx_rim_alpha(vec2<i32>(xi + 1, yi - 1), ri) + fx_rim_alpha(vec2<i32>(xi - 1, yi + 1), ri) + 2.0 * fx_rim_alpha(vec2<i32>(xi, yi + 1), ri) + fx_rim_alpha(vec2<i32>(xi + 1, yi + 1), ri);
    let mag = length(vec2<f32>(gx, gy));
    var side = 1.0;
    if (mode < 0.5 && mag > 0.00001) {
        side = clamp(dot(vec2<f32>(gx, gy) / mag, vec2<f32>(-L.x, -L.y)), 0.0, 1.0);
    }
    return vec4<f32>(fx_glow_mix_rim(color.rgb, rim, band * side * k, blend), color.a);
}"#
    )
}

/// Oil painting: classic Kuwahara smoothing (mirrors `apply_oil_paint`).
/// Quadrant layout, mean/variance order, and straight-space sampling all
/// match the CPU kernel exactly.
pub fn oil_paint_resample() -> ColorFilter {
    color_filter!(
        "oil_paint_resample",
        r#"fn fx_oil_texel(px: vec2<i32>, res: vec2<i32>) -> vec3<f32> {
    if (px.x < 0 || px.y < 0 || px.x >= res.x || px.y >= res.y) {
        return vec3<f32>(0.0);
    }
    return textureLoad(src_tex, px, 0).rgb;
}
fn fx_oil_paint(uv: vec2<f32>, color: vec4<f32>, radius: f32, amount: f32, res: vec2<f32>) -> vec4<f32> {
    if (color.a <= 0.0) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let r = i32(clamp(floor(radius + 0.5), 1.0, 4.0));
    let ri = vec2<i32>(i32(res.x), i32(res.y));
    let xi = i32(floor(X.x + 0.5));
    let yi = i32(floor(X.y + 0.5));
    var best = color.rgb;
    var best_v = 1e10;
    for (var q = 0; q < 4; q++) {
        var mean = vec3<f32>(0.0);
        var sq = vec3<f32>(0.0);
        var n = 0.0;
        for (var j = -r; j <= 0; j++) {
            for (var i = -r; i <= 0; i++) {
                var o = vec2<i32>(i, j);
                if (q == 1) {
                    o.x = -o.x;
                } else if (q == 2) {
                    o = -o;
                } else if (q == 3) {
                    o.y = -o.y;
                }
                let c = fx_oil_texel(vec2<i32>(xi, yi) + o, ri);
                mean += c;
                sq += c * c;
                n += 1.0;
            }
        }
        mean /= n;
        let va = abs(sq / n - mean * mean);
        let v = va.r + va.g + va.b;
        if (v < best_v) {
            best_v = v;
            best = mean;
        }
    }
    let k = clamp(amount / 100.0, 0.0, 1.0);
    return vec4<f32>(mix(color.rgb, best, k), color.a);
}"#
    )
}

/// Stock directional blur (mirrors `dir_blur`): 1D line gather along
/// `angle` (deg) spanning `length` px. Taps = clamp(len as int, 2, 48).
/// `len < 0.5` leaves the buffer untouched (CPU early-out).
pub fn stock_directional_blur_resample() -> ColorFilter {
    color_filter!(
        "stock_directional_blur_resample",
        r#"fn fx_stock_directional_blur_c(uv: vec2<f32>, color: vec4<f32>, angle: f32, length: f32, res: vec2<f32>) -> vec4<f32> {
    let len = clamp(length, 0.0, 200.0);
    if (len < 0.5) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let rad = radians(angle);
    let d = vec2<f32>(cos(rad), sin(rad));
    let taps = clamp(i32(len), 2, 48);
    var acc = vec4<f32>(0.0);
    for (var i: i32 = 0; i < taps; i++) {
        let t = (f32(i) / f32(taps - 1) - 0.5) * len;
        acc += fx_sample_cpu_pm(X + d * t, res);
    }
    let a = acc.a / f32(taps);
    return vec4<f32>(select(acc.rgb / f32(taps), acc.rgb / acc.a, acc.a > 0.0), a);
}"#
    )
}

/// Stock motion blur (identical kernel to directional blur).
pub fn stock_motion_blur_resample() -> ColorFilter {
    color_filter!(
        "stock_motion_blur_resample",
        r#"fn fx_stock_motion_blur_c(uv: vec2<f32>, color: vec4<f32>, angle: f32, length: f32, res: vec2<f32>) -> vec4<f32> {
    let len = clamp(length, 0.0, 200.0);
    if (len < 0.5) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let rad = radians(angle);
    let d = vec2<f32>(cos(rad), sin(rad));
    let taps = clamp(i32(len), 2, 48);
    var acc = vec4<f32>(0.0);
    for (var i: i32 = 0; i < taps; i++) {
        let t = (f32(i) / f32(taps - 1) - 0.5) * len;
        acc += fx_sample_cpu_pm(X + d * t, res);
    }
    let a = acc.a / f32(taps);
    return vec4<f32>(select(acc.rgb / f32(taps), acc.rgb / acc.a, acc.a > 0.0), a);
}"#
    )
}

/// Stock radial blur (mirrors `k_radial`, zoom=false): 16 taps swept
/// around the frame center. `strength < 0.25` leaves the pixel unchanged.
pub fn stock_radial_blur_resample() -> ColorFilter {
    color_filter!(
        "stock_radial_blur_resample",
        r#"fn fx_stock_radial_blur_c(uv: vec2<f32>, color: vec4<f32>, amount_p: f32, falloff_p: f32, zoom: f32, res: vec2<f32>) -> vec4<f32> {
    let amount = clamp(amount_p / 100.0, 0.0, 1.0);
    let fall = clamp(falloff_p / 100.0, 0.0, 1.0);
    if (amount <= 0.001) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let c = res * 0.5;
    let max_r = min(res.x, res.y) * 0.5;
    let dx = X.x - c.x;
    let dy = X.y - c.y;
    let r = sqrt(dx * dx + dy * dy) / max(max_r, 1.0);
    let edge = clamp(r * (1.0 - fall * 0.7), 0.0, 1.0);
    let strength = amount * edge * max_r * 0.12;
    if (strength < 0.25) {
        return color;
    }
    var ux = 0.0;
    var uy = 0.0;
    if (r >= 0.00001) {
        ux = dx / (r * max(max_r, 1.0));
        uy = dy / (r * max(max_r, 1.0));
    }
    var acc = vec4<f32>(0.0);
    for (var i: i32 = 0; i < 16; i++) {
        let t = (f32(i) / 15.0 - 0.5) * strength;
        var off = vec2<f32>(-uy * t, ux * t);
        if (zoom > 0.5) {
            off = vec2<f32>(ux * t, uy * t);
        }
        acc += fx_sample_cpu_pm(X + off, res);
    }
    let a = acc.a / 16.0;
    return vec4<f32>(select(acc.rgb / 16.0, acc.rgb / acc.a, acc.a > 0.0), a);
}"#
    )
}

/// Stock zoom blur (mirrors `k_radial`, zoom=true): taps recede along the ray.
pub fn stock_zoom_blur_resample() -> ColorFilter {
    color_filter!(
        "stock_zoom_blur_resample",
        r#"fn fx_stock_zoom_blur_c(uv: vec2<f32>, color: vec4<f32>, amount_p: f32, falloff_p: f32, zoom: f32, res: vec2<f32>) -> vec4<f32> {
    let amount = clamp(amount_p / 100.0, 0.0, 1.0);
    let fall = clamp(falloff_p / 100.0, 0.0, 1.0);
    if (amount <= 0.001) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let c = res * 0.5;
    let max_r = min(res.x, res.y) * 0.5;
    let dx = X.x - c.x;
    let dy = X.y - c.y;
    let r = sqrt(dx * dx + dy * dy) / max(max_r, 1.0);
    let edge = clamp(r * (1.0 - fall * 0.7), 0.0, 1.0);
    let strength = amount * edge * max_r * 0.12;
    if (strength < 0.25) {
        return color;
    }
    var ux = 0.0;
    var uy = 0.0;
    if (r >= 0.00001) {
        ux = dx / (r * max(max_r, 1.0));
        uy = dy / (r * max(max_r, 1.0));
    }
    var acc = vec4<f32>(0.0);
    for (var i: i32 = 0; i < 16; i++) {
        let t = (f32(i) / 15.0 - 0.5) * strength;
        var off = vec2<f32>(-uy * t, ux * t);
        if (zoom > 0.5) {
            off = vec2<f32>(ux * t, uy * t);
        }
        acc += fx_sample_cpu_pm(X + off, res);
    }
    let a = acc.a / 16.0;
    return vec4<f32>(select(acc.rgb / 16.0, acc.rgb / acc.a, acc.a > 0.0), a);
}"#
    )
}

/// Stock bilateral blur (mirrors `k_bilateral`): two range-weighted 1D
/// passes (H then V) FUSED into one fragment evaluation — the V pass
/// recomputes its H-row values from source texels in registers, so no u8
/// intermediate ever carries the alpha-normalized luminance the weights
/// read (a separate compute path provably destroys faint centers: pass-1
/// alpha below 1/255 quantizes to zero, flipping pass-2 weights ~100x).
/// Radius is capped at 4 (81 taps max): cheap and D3D-safe (plain loops).
pub fn stock_bilateral_resample() -> ColorFilter {
    color_filter!(
        "stock_bilateral_resample",
        r#"fn fx_bi_px(px: vec2<i32>, res: vec2<i32>) -> vec4<f32> {
    if (px.x < 0 || px.y < 0 || px.x >= res.x || px.y >= res.y) {
        return vec4<f32>(0.0);
    }
    let t = textureLoad(src_tex, px, 0);
    return vec4<f32>(t.rgb * t.a, t.a);
}
fn fx_bi_lum(t: vec4<f32>) -> f32 {
    return (0.299 * t.r + 0.587 * t.g + 0.114 * t.b) / max(t.a, 0.000001);
}
fn fx_bi_h(cx: i32, cy: i32, r: i32, range: f32, res: vec2<i32>) -> vec4<f32> {
    let c = fx_bi_px(vec2<i32>(cx, cy), res);
    let lc = fx_bi_lum(c);
    var acc = c;
    var wsum = 1.0;
    for (var i: i32 = -r; i <= r; i++) {
        if (i == 0) {
            continue;
        }
        let sx = cx + i;
        if (sx < 0 || sx >= res.x) {
            continue;
        }
        let s = fx_bi_px(vec2<i32>(sx, cy), res);
        let w = exp(-abs(lc - fx_bi_lum(s)) / range);
        acc += s * w;
        wsum += w;
    }
    return acc / wsum;
}
fn fx_stock_bilateral_c(uv: vec2<f32>, color: vec4<f32>, radius_p: f32, range_p: f32, res: vec2<f32>) -> vec4<f32> {
    let r = i32(min(clamp(radius_p, 0.0, 10.0), 4.0));
    let range = clamp(range_p / 100.0, 0.01, 1.0);
    if (r < 1) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let ri = vec2<i32>(i32(res.x), i32(res.y));
    let xi = i32(floor(X.x + 0.5));
    let yi = i32(floor(X.y + 0.5));
    let c0 = fx_bi_h(xi, yi, r, range, ri);
    let lc0 = fx_bi_lum(c0);
    var acc = c0;
    var wsum = 1.0;
    for (var j: i32 = -r; j <= r; j++) {
        if (j == 0) {
            continue;
        }
        let sy = yi + j;
        if (sy < 0 || sy >= ri.y) {
            continue;
        }
        let s = fx_bi_h(xi, sy, r, range, ri);
        let w = exp(-abs(lc0 - fx_bi_lum(s)) / range);
        acc += s * w;
        wsum += w;
    }
    let inv = 1.0 / wsum;
    let a = acc.a * inv;
    return vec4<f32>(select(acc.rgb * inv, acc.rgb / acc.a, acc.a > 0.0), a);
}"#
    )
}

/// Stock Card 3D (mirrors `k_card_3d` via the shared plan): inverse
/// homography in uniforms (row-major, baked by `card_3d_plan`) with a
/// TRUE projective divide — not the bilinear approximation the corner
/// pin twin uses. The projection evaluates at the texel-corner lattice
/// (`uv * res - 0.5`, the CPU `remap` convention): perspective slopes
/// would otherwise shift edges by the center/corner half-texel.
pub fn stock_card_3d_resample() -> ColorFilter {
    color_filter!(
        "stock_card_3d_resample",
        r#"fn fx_stock_card_3d_c(uv: vec2<f32>, color: vec4<f32>, r0: vec3<f32>, r1: vec3<f32>, r2: vec3<f32>, res: vec2<f32>) -> vec4<f32> {
    let X = uv * res - vec2<f32>(0.5);
    let u = X / res;
    let w = r2.x * u.x + r2.y * u.y + r2.z;
    if (abs(w) < 0.000001) {
        return vec4<f32>(0.0);
    }
    let s = vec2<f32>(
        (r0.x * u.x + r0.y * u.y + r0.z) / w,
        (r1.x * u.x + r1.y * u.y + r1.z) / w
    ) * res;
    return fx_sample_cpu(s, res);
}"#
    )
}

/// Stock wave displacement (mirrors `k_wave`).
pub fn stock_wave_resample() -> ColorFilter {
    color_filter!(
        "stock_wave_resample",
        r#"fn fx_stock_wave_c(uv: vec2<f32>, color: vec4<f32>, amplitude: f32, wavelength: f32, direction: f32, res: vec2<f32>) -> vec4<f32> {
    let X = uv * res - vec2<f32>(0.5);
    let rad = radians(direction);
    let d = vec2<f32>(cos(rad), sin(rad));
    let k = 6.28318530718 / max(wavelength, 2.0);
    let ph = dot(X, d) * k;
    let o = sin(ph) * amplitude;
    return fx_sample_cpu(X + vec2<f32>(-d.y * o, d.x * o), res);
}"#
    )
}

/// Stock ripple rings (mirrors `k_ripple`).
pub fn stock_ripple_resample() -> ColorFilter {
    color_filter!(
        "stock_ripple_resample",
        r#"fn fx_stock_ripple_c(uv: vec2<f32>, color: vec4<f32>, amplitude: f32, wavelength: f32, res: vec2<f32>) -> vec4<f32> {
    let X = uv * res - vec2<f32>(0.5);
    let dx = X.x - res.x * 0.5;
    let dy = X.y - res.y * 0.5;
    let r = max(sqrt(dx * dx + dy * dy), 0.001);
    let k = 6.28318530718 / max(wavelength, 2.0);
    let off = sin(r * k) * amplitude * exp(-r / (min(res.x, res.y) * 0.75));
    return fx_sample_cpu(X - vec2<f32>(dx / r * off, dy / r * off), res);
}"#
    )
}

/// Stock twirl (mirrors `k_twirl` via the `polar_remap` helper shape).
pub fn stock_twirl_resample() -> ColorFilter {
    color_filter!(
        "stock_twirl_resample",
        r#"fn fx_stock_twirl_c(uv: vec2<f32>, color: vec4<f32>, angle: f32, radius: f32, res: vec2<f32>) -> vec4<f32> {
    let X = uv * res - vec2<f32>(0.5);
    let c = res * 0.5;
    let m = min(res.x, res.y) * 0.5;
    let rmax = clamp(radius / 100.0, 0.02, 1.0);
    let dx = X.x - c.x;
    let dy = X.y - c.y;
    let r = sqrt(dx * dx + dy * dy) / m;
    if (r > rmax || r < 0.00001) {
        return color;
    }
    let th = atan2(dy, dx);
    let t = r / rmax;
    let tht = th + radians(angle) * (1.0 - t);
    let rn = min(t * rmax * m, m * 1.5);
    return fx_sample_cpu(c + vec2<f32>(cos(tht), sin(tht)) * rn, res);
}"#
    )
}

/// Stock dome bulge / pinch (mirrors `k_bulge`).
pub fn stock_bulge_resample() -> ColorFilter {
    color_filter!(
        "stock_bulge_resample",
        r#"fn fx_stock_bulge_c(uv: vec2<f32>, color: vec4<f32>, amount: f32, radius: f32, res: vec2<f32>) -> vec4<f32> {
    let X = uv * res - vec2<f32>(0.5);
    let c = res * 0.5;
    let m = min(res.x, res.y) * 0.5;
    let rmax = clamp(radius / 100.0, 0.02, 1.0);
    let dx = X.x - c.x;
    let dy = X.y - c.y;
    let r = sqrt(dx * dx + dy * dy) / m;
    if (r > rmax || r < 0.00001) {
        return color;
    }
    let th = atan2(dy, dx);
    let t = r / rmax;
    let amt = amount / 100.0;
    let rt = max(t + amt * (1.0 - t * t) * 0.35 * (1.0 - t), 0.0);
    let rn = min(rt * rmax * m, m * 1.5);
    return fx_sample_cpu(c + vec2<f32>(cos(th), sin(th)) * rn, res);
}"#
    )
}

/// Stock spherical lens (mirrors `k_spherize`).
pub fn stock_spherize_resample() -> ColorFilter {
    color_filter!(
        "stock_spherize_resample",
        r#"fn fx_stock_spherize_c(uv: vec2<f32>, color: vec4<f32>, amount: f32, radius: f32, res: vec2<f32>) -> vec4<f32> {
    let X = uv * res - vec2<f32>(0.5);
    let c = res * 0.5;
    let m = min(res.x, res.y) * 0.5;
    let rmax = clamp(radius / 100.0, 0.02, 1.0);
    let dx = X.x - c.x;
    let dy = X.y - c.y;
    let r = sqrt(dx * dx + dy * dy) / m;
    if (r > rmax || r < 0.00001) {
        return color;
    }
    let th = atan2(dy, dx);
    let t = r / rmax;
    let amt = amount / 100.0;
    let rt = max(t * (1.0 - amt * 0.45 * (1.0 - t * t)), 0.0);
    let rn = min(rt * rmax * m, m * 1.5);
    return fx_sample_cpu(c + vec2<f32>(cos(th), sin(th)) * rn, res);
}"#
    )
}

/// Stock barrel / pincushion (mirrors `k_lens_distortion`).
pub fn stock_lens_distortion_resample() -> ColorFilter {
    color_filter!(
        "stock_lens_distortion_resample",
        r#"fn fx_stock_lens_distortion_c(uv: vec2<f32>, color: vec4<f32>, amount: f32, zoom: f32, res: vec2<f32>) -> vec4<f32> {
    let X = uv * res - vec2<f32>(0.5);
    let c = res * 0.5;
    let m = min(res.x, res.y) * 0.5;
    let n = (X - c) / vec2<f32>(m, m);
    let r2 = dot(n, n);
    let s = 1.0 / max(1.0 + amount / 100.0 * r2, 0.2) / max(zoom / 100.0, 0.5);
    return fx_sample_cpu(c + n * s * m, res);
}"#
    )
}

/// Stock mirror (mirrors `k_mirror`).
pub fn stock_mirror_resample() -> ColorFilter {
    color_filter!(
        "stock_mirror_resample",
        r#"fn fx_stock_mirror_c(uv: vec2<f32>, color: vec4<f32>, mode: f32, center: f32, res: vec2<f32>) -> vec4<f32> {
    let mi = i32(floor(mode + 0.5));
    if (mi < 0 || mi > 2) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let cx = res.x * center / 100.0;
    let cy = res.y * center / 100.0;
    var s = X;
    if (mi == 0 || mi == 2) {
        s.x = 2.0 * cx - X.x;
    }
    if (mi == 1 || mi == 2) {
        s.y = 2.0 * cy - X.y;
    }
    return fx_sample_cpu(s, res);
}"#
    )
}

/// Stock repeat (mirrors `k_repeat`): nearest-neighbor tile pick, so a raw
/// `texelFetch` — no bilinear helper.
pub fn stock_repeat_resample() -> ColorFilter {
    color_filter!(
        "stock_repeat_resample",
        r#"fn fx_stock_repeat_c(uv: vec2<f32>, color: vec4<f32>, tiles_x: f32, tiles_y: f32, res: vec2<f32>) -> vec4<f32> {
    let tx = max(floor(tiles_x + 0.5), 1.0);
    let ty = max(floor(tiles_y + 0.5), 1.0);
    if (tx <= 1.0 && ty <= 1.0) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let fx = X.x * tx / res.x - floor(X.x * tx / res.x);
    let fy = X.y * ty / res.y - floor(X.y * ty / res.y);
    let sx = i32(fx * res.x);
    let sy = i32(fy * res.y);
    return textureLoad(src_tex, vec2<i32>(sx, sy), 0);
}"#
    )
}

/// Stock offset (mirrors `k_offset`): wrapped bilinear via the CPU-exact
/// sampler (the fringe mixes toward transparency like `FloatBuf::sample`).
pub fn stock_offset_resample() -> ColorFilter {
    color_filter!(
        "stock_offset_resample",
        r#"fn fx_stock_offset_c(uv: vec2<f32>, color: vec4<f32>, shift_x: f32, shift_y: f32, res: vec2<f32>) -> vec4<f32> {
    let X = uv * res - vec2<f32>(0.5);
    let sh = vec2<f32>(shift_x, shift_y) / 100.0 * res;
    var s = X - sh;
    s = s - floor(s / res) * res;
    return fx_sample_cpu(s, res);
}"#
    )
}

/// Stock corner-pin project (mirrors `k_corner_pin` via the shared plan):
/// inverse homography in uniforms (row-major, baked by `corner_pin_plan`)
/// with a true perspective divide. Evaluates at the texel-corner lattice
/// like the CPU `remap` loop (see the Card3D twin note).
pub fn stock_corner_pin_resample() -> ColorFilter {
    color_filter!(
        "stock_corner_pin_resample",
        r#"fn fx_stock_corner_pin_c(uv: vec2<f32>, color: vec4<f32>, r0: vec3<f32>, r1: vec3<f32>, r2: vec3<f32>, res: vec2<f32>) -> vec4<f32> {
    let X = uv * res - vec2<f32>(0.5);
    let u = X / res;
    let w = r2.x * u.x + r2.y * u.y + r2.z;
    if (abs(w) < 0.000001) {
        return vec4<f32>(0.0);
    }
    let s = vec2<f32>(
        (r0.x * u.x + r0.y * u.y + r0.z) / w,
        (r1.x * u.x + r1.y * u.y + r1.z) / w
    ) * res;
    return fx_sample_cpu(s, res);
}"#
    )
}

/// Stock reframe (mirrors `k_reframe`): zoom-about-center with offset, in
/// pixel space so non-square frames match the CPU kernel exactly.
pub fn stock_reframe_resample() -> ColorFilter {
    color_filter!(
        "stock_reframe_resample",
        r#"fn fx_stock_reframe_c(uv: vec2<f32>, color: vec4<f32>, scale: f32, ox: f32, oy: f32, res: vec2<f32>) -> vec4<f32> {
    let sc = max(scale / 100.0, 0.1);
    if (abs(sc - 1.0) < 0.001 && abs(ox / 100.0) < 0.001 && abs(oy / 100.0) < 0.001) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let cx = res.x * (0.5 + ox / 100.0 * 0.5);
    let cy = res.y * (0.5 + oy / 100.0 * 0.5);
    let s = vec2<f32>(cx + (X.x - res.x * 0.5) / sc, cy + (X.y - res.y * 0.5) / sc);
    return fx_sample_cpu(s, res);
}"#
    )
}

/// Stock liquify (mirrors `k_liquify`): radial push + twirl about a center
/// in pixel space, so the falloff stays circular on any frame.
pub fn stock_liquify_resample() -> ColorFilter {
    color_filter!(
        "stock_liquify_resample",
        r#"fn fx_stock_liquify_c(uv: vec2<f32>, color: vec4<f32>, pc: vec2<f32>, radius: f32, strength: f32, twirl: f32, res: vec2<f32>) -> vec4<f32> {
    let stren = strength / 100.0;
    let tw = radians(twirl);
    if (abs(stren) < 0.001 && abs(tw) < 0.001) {
        return color;
    }
    let X = uv * res - vec2<f32>(0.5);
    let c = vec2<f32>(res.x * (0.5 + pc.x / 100.0 * 0.5), res.y * (0.5 + pc.y / 100.0 * 0.5));
    let m = min(res.x, res.y) * 0.5;
    let rmax = clamp(radius / 100.0, 0.02, 1.0) * m;
    let d = X - c;
    let r = length(d);
    if (r > rmax || r < 0.0001) {
        return color;
    }
    let fall = 1.0 - r / rmax;
    let push = stren * fall * fall * m * 0.4;
    let th = atan2(d.y, d.x) + tw * fall;
    let nr = max(r - push, 0.0);
    return fx_sample_cpu(c + nr * vec2<f32>(cos(th), sin(th)), res);
}"#
    )
}
pub fn stock_pixelate_resample() -> ColorFilter {
    color_filter!(
        "stock_pixelate_resample",
        r#"fn fx_stock_pixelate_c(uv: vec2<f32>, color: vec4<f32>, size: f32, res: vec2<f32>) -> vec4<f32> {
    let n = clamp(size, 1.0, 128.0);
    let X = uv * res - vec2<f32>(0.5);
    let bx = min(floor(X.x / n) * n + n * 0.5, res.x - 1.0);
    let by = min(floor(X.y / n) * n + n * 0.5, res.y - 1.0);
    return fx_sample_cpu(vec2<f32>(bx, by), res);
}"#
    )
}

/// Stock long-shadow march stage (mirrors `k_long_shadow` up to the blur):
/// max mask alpha along the shadow ray with distance fade, near→far tint.
/// Emits straight bytes (tint, alpha) exactly like the CPU `to_rgba8`
/// feeds its blur, so the shared gaussian + under-merge stages agree by
/// construction. Params/colors come from uniforms.
pub fn stock_long_shadow_march() -> ColorFilter {
    color_filter!(
        "stock_long_shadow_march",
        r#"fn fx_stock_long_shadow_march(uv: vec2<f32>, color: vec4<f32>, res: vec2<f32>) -> vec4<f32> {
    let angle = radians(u.params[0].x);
    let dist = clamp(u.params[0].y, 0.0, 1024.0);
    let steps = i32(clamp(floor(u.params[0].z + 0.5), 1.0, 64.0));
    let fade = clamp(u.params[0].w / 100.0, 0.0, 1.0);
    let opacity = clamp(u.params[1].x / 100.0, 0.0, 1.0);
    let expand = clamp(u.params[1].z, -50.0, 50.0) / 100.0;
    let mode = floor(u.params[1].w + 0.5);
    let strength = clamp(u.params[2].x / 100.0, 0.0, 1.0);
    let stride = clamp(u.params[2].y, 1.0, 8.0);
    let near = u.colors[0].rgb;
    let far = u.colors[1].rgb;
    if (dist < 0.5 || strength <= 0.001) {
        return vec4<f32>(0.0);
    }
    let X = uv * res - vec2<f32>(0.5);
    let dir = vec2<f32>(cos(angle), sin(angle));
    let exp = 1.0 + fade * 3.0;
    var best = 0.0;
    var best_t = 0.0;
    var t = stride;
    for (var i = 0; i < 64; i += 1) {
        if (i >= steps || t > dist) {
            break;
        }
        let m = clamp(fx_sample_cpu(X - dir * t, res).a + expand, 0.0, 1.0);
        var tq = t;
        if (stride > 1.0) {
            tq = floor(t / stride) * stride;
        }
        let fall = 1.0 - clamp(tq / max(dist, 1.0), 0.0, 1.0);
        let v = m * pow(fall, exp);
        if (v > best) {
            best = v;
            best_t = clamp(tq / max(dist, 1.0), 0.0, 1.0);
        }
        t += stride;
    }
    if (best <= 0.003) {
        return vec4<f32>(0.0);
    }
    if (mode < 1.5 && color.a > 0.5) {
        return vec4<f32>(0.0);
    }
    let a = min(best * opacity * strength, 1.0);
    if (a <= 0.0) {
        return vec4<f32>(0.0);
    }
    let tint = mix(near, far, best_t);
    return vec4<f32>(tint, a);
}"#
    )
}

/// Stock halo ring (mirrors `k_halo`): analytic centered ring with
/// warmth-tinted falloff. Pure point math — no sampling — so
/// single-pass parity is exact. Composites in premultiplied space
/// exactly like the CPU kernel, then straightens for the chain (the
/// same op order as the CPU write-back).
pub fn stock_halo() -> ColorFilter {
    color_filter!(
        "stock_halo",
        r#"fn fx_stock_halo(uv: vec2<f32>, color: vec4<f32>, intensity: f32, radius: f32, warmth: f32, res: vec2<f32>) -> vec4<f32> {
    let k = clamp(intensity / 100.0, 0.0, 1.0);
    if (k <= 0.001) {
        return color;
    }
    let w = max(res.x, 1.0);
    let h = max(res.y, 1.0);
    let r0 = clamp(radius / 100.0, 0.02, 1.0) * min(w, h) * 0.5;
    let wt = warmth / 100.0;
    let X = uv * res - vec2<f32>(0.5);
    let dc = length(vec2<f32>(X.x - w * 0.5, X.y - h * 0.5));
    let sig = r0 * 0.45 + 1.0;
    let ring = exp(-((dc - r0) * (dc - r0)) / (2.0 * sig * sig));
    let m = min(ring * k, 1.0);
    let tint = vec3<f32>(0.7 + 0.3 * wt, 0.6, 0.55 - 0.3 * wt);
    let na = min(color.a + m, 1.0);
    if (na <= 0.0) {
        return color;
    }
    let rgb = min(color.rgb * color.a + m * tint, vec3<f32>(1.0));
    return vec4<f32>(rgb / na, na);
}"#
    )
}

/// Stock streaks (mirrors `k_streaks`): 1D highlight smear screened over
/// the source. Single pass, all float: the mask is smooth-to-zero at its
/// contour, the 48-tap footprint makes exact-zero straddles uninhabitable
/// on real gradients, and magnitudes agree sub-LSB (no Glow-style u8
/// store + normalize anywhere in the path).
pub fn stock_streaks() -> ColorFilter {
    color_filter!(
        "stock_streaks",
        r#"fn fx_streaks_mask(s: vec4<f32>, threshold: f32) -> f32 {
    let th = clamp(threshold / 100.0, 0.0, 1.0);
    let l = dot(s.rgb, vec3<f32>(0.299, 0.587, 0.114));
    if (l <= th) {
        return 0.0;
    }
    return clamp((l - th) / max(1.0 - th, 0.001), 0.0, 1.0);
}
fn fx_stock_streaks(uv: vec2<f32>, color: vec4<f32>, intensity: f32, length: f32, angle_deg: f32, res: vec2<f32>) -> vec4<f32> {
    if (intensity <= 0.01) {
        return color;
    }
    let len = clamp(max(length, 8.0), 0.0, 200.0);
    let rad = radians(angle_deg);
    let dir = vec2<f32>(cos(rad), sin(rad));
    // Rust `as usize` truncates: match it exactly (not round).
    let taps = i32(clamp(floor(len), 2.0, 48.0));
    let X = uv * res - vec2<f32>(0.5);
    var acc = vec4<f32>(0.0);
    for (var i = 0; i < 48; i += 1) {
        if (i >= taps) {
            break;
        }
        let t = (f32(i) / max(f32(taps - 1), 1.0) - 0.5) * len;
        let s = fx_sample_cpu(X + dir * t, res);
        let m = fx_streaks_mask(s, 55.0) * s.a;
        acc += vec4<f32>(m, m, m, m);
    }
    let st = acc / max(f32(taps), 1.0);
    let k = clamp(intensity / 100.0, 0.0, 1.0);
    if (st.a <= 0.0) {
        return color;
    }
    let ib = 1.0 / max(st.a, 0.000001);
    let sb = clamp(st.rgb * ib, vec3<f32>(0.0), vec3<f32>(1.0));
    if (color.a <= 0.0) {
        return vec4<f32>(sb, clamp(st.a * k, 0.0, 1.0));
    }
    let screened = vec3<f32>(1.0) - (vec3<f32>(1.0) - color.rgb) * (vec3<f32>(1.0) - sb * k);
    return vec4<f32>(clamp(screened, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
}"#
    )
}

/// Stock light rays (mirrors `k_light_rays`): thresholded-mask march
/// with decay toward a light angle, tinted and added over the source.
/// Single pass, all float: the mask is smooth-to-zero at its contour
/// and the composite is magnitude-proportional, so u8 rounding stays
/// sub-LSB. Jitter uses interleaved-gradient noise (bit-close on CPU
/// and GPU — unlike sin-hash, which fract-amplifies float error).
pub fn stock_light_rays() -> ColorFilter {
    color_filter!(
        "stock_light_rays",
        r#"fn fx_rays_ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}
fn fx_rays_mask(s: vec4<f32>, th: f32, knee: f32) -> f32 {
    let m = clamp((dot(s.rgb, vec3<f32>(0.299, 0.587, 0.114)) - th) / (knee + 0.001) + 0.5, 0.0, 1.0);
    return m * m * (3.0 - 2.0 * m);
}
fn fx_stock_light_rays(uv: vec2<f32>, color: vec4<f32>, p0: vec4<f32>, p1: vec4<f32>, p2: vec4<f32>, tint: vec3<f32>, res: vec2<f32>) -> vec4<f32> {
    let inten = p0.x;
    let len = p0.y;
    if (inten <= 0.01 || len < 0.5) {
        return color;
    }
    let th = clamp(p0.w / 100.0, 0.0, 1.0);
    let knee = max(clamp(p1.x, 0.0, 50.0), 1.0) / 100.0 + 0.001;
    let density = 0.4 + p1.y / 100.0 * 1.4;
    let decay = clamp(p1.z / 100.0, 0.8, 1.0);
    let exposure = p1.w / 100.0;
    let taps = i32(clamp(floor(p2.x + 0.5), 8.0, 64.0));
    let jitter = clamp(p2.y, 0.0, 1.0);
    let blend_screen = floor(p2.z + 0.5) >= 1.0;
    let mixv = clamp(p2.w / 100.0, 0.0, 1.0);
    let rad = radians(p0.z);
    let dir = vec2<f32>(cos(rad), sin(rad));
    let k = clamp(inten / 100.0, 0.0, 2.0) * mixv * (0.4 + exposure);
    let X = uv * res - vec2<f32>(0.5);
    var j = 0.0;
    if (jitter > 0.5) {
        j = fx_rays_ign(X) - 0.5;
    }
    var acc = 0.0;
    var wsum = 0.0;
    var wgt = 1.0;
    for (var i = 0; i < 64; i += 1) {
        if (i >= taps) {
            break;
        }
        let t = (f32(i) + 0.5 + j) / f32(taps) * len * density;
        let s = fx_sample_cpu(X - dir * t, res);
        acc += fx_rays_mask(s, th, knee) * s.a * wgt;
        wsum += wgt;
        wgt *= decay;
    }
    let v = min(acc / max(wsum, 0.00001) * k, 2.0);
    if (v <= 0.0) {
        return color;
    }
    let oa = color.a;
    let ray = v * tint;
    if (oa <= 0.0) {
        let a = clamp(v, 0.0, 1.0);
        let pm = clamp(ray, vec3<f32>(0.0), vec3<f32>(1.0));
        return vec4<f32>(pm / max(a, 0.000001), a);
    }
    if (blend_screen) {
        let gstr = ray / max(clamp(v, 0.0, 1.0), 0.000001);
        let screened = vec3<f32>(1.0) - (vec3<f32>(1.0) - color.rgb) * (vec3<f32>(1.0) - gstr);
        return vec4<f32>(clamp(screened, vec3<f32>(0.0), vec3<f32>(1.0)), oa);
    }
    let rgb = min(color.rgb * oa + ray * oa, vec3<f32>(1.0));
    return vec4<f32>(rgb / max(oa, 0.000001), oa);
}"#
    )
}

/// Stock god rays (mirrors `k_god_rays`): radial march toward a light
/// center with decay, beam modulation, and additive composite. Same
/// single-pass float contract as light rays (smooth mask, IGN jitter,
/// magnitude-proportional add).
pub fn stock_god_rays() -> ColorFilter {
    color_filter!(
        "stock_god_rays",
        r#"fn fx_god_ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}
fn fx_god_mask(s: vec4<f32>, th: f32, knee: f32) -> f32 {
    let m = clamp((dot(s.rgb, vec3<f32>(0.299, 0.587, 0.114)) - th) / (knee + 0.001) + 0.5, 0.0, 1.0);
    return m * m * (3.0 - 2.0 * m);
}
fn fx_stock_god_rays(uv: vec2<f32>, color: vec4<f32>, p0: vec4<f32>, p1: vec4<f32>, p2: vec4<f32>, tint: vec3<f32>, res: vec2<f32>) -> vec4<f32> {
    let inten = p0.x;
    if (inten <= 0.01) {
        return color;
    }
    let cx = max(res.x, 1.0) * p0.w / 100.0;
    let cy = max(res.y, 1.0) * p1.x / 100.0;
    let th = clamp(p1.y / 100.0, 0.0, 1.0);
    let knee = max(clamp(p1.z, 0.0, 50.0), 1.0) / 100.0 + 0.001;
    let weight = p1.w / 100.0;
    let exposure = p2.x / 100.0;
    let taps = i32(clamp(floor(p2.y + 0.5), 8.0, 64.0));
    let jitter = clamp(p2.z, 0.0, 1.0);
    let beams = clamp(p2.w / 100.0, 0.0, 1.0);
    let density = 0.5 + p0.y / 100.0 * 1.5;
    let dk = clamp(p0.z, 0.8, 1.0);
    let k = clamp(inten / 100.0, 0.0, 2.0) * (0.3 + weight * 1.4) * (0.4 + exposure);
    let X = uv * res - vec2<f32>(0.5);
    let dx = X.x - cx;
    let dy = X.y - cy;
    var j = 0.0;
    if (jitter > 0.5) {
        j = fx_god_ign(X) - 0.5;
    }
    var acc = 0.0;
    var wsum = 0.0;
    var wgt = 1.0;
    for (var i = 0; i < 64; i += 1) {
        if (i >= taps) {
            break;
        }
        let t = (f32(i) + 0.5 + j) / f32(taps) * density;
        let s = fx_sample_cpu(vec2<f32>(cx + dx * (1.0 - t * 0.5), cy + dy * (1.0 - t * 0.5)), res);
        acc += fx_god_mask(s, th, knee) * s.a * wgt;
        wsum += wgt;
        wgt *= dk;
    }
    var v = acc / max(wsum, 0.00001) * k;
    if (beams > 0.01) {
        let ang = atan2(dy, dx);
        let beam = 0.72 + 0.28 * (0.6 * sin(ang * 9.0) + 0.4 * sin(ang * 17.0 + 1.7));
        v *= 1.0 - beams + beams * beam;
    }
    if (v <= 0.0) {
        return color;
    }
    let oa = color.a;
    let ray = v * tint;
    if (oa <= 0.0) {
        let a = clamp(v, 0.0, 1.0);
        let pm = clamp(ray, vec3<f32>(0.0), vec3<f32>(1.0));
        return vec4<f32>(pm / max(a, 0.000001), a);
    }
    let rgb = min(color.rgb * oa + ray * oa, vec3<f32>(1.0));
    return vec4<f32>(rgb / max(oa, 0.000001), oa);
}"#
    )
}

/// Stock lens flare (mirrors `k_lens_flare`): hot spot + mirrored ghost
/// discs with chromatic fringing + halo ring, gated by scene heat, plus
/// an anamorphic streak stage. All additive/analytic in one pass (the
/// streak helper is inlined — twins stay self-contained); the heat gate
/// is continuous so u8 rounding stays proportional.
pub fn stock_lens_flare() -> ColorFilter {
    color_filter!(
        "stock_lens_flare",
        r#"fn fx_flare_add(p: vec2<f32>, hx: f32, hy: f32, cx: f32, cy: f32, ghosts: i32, dispersal: f32, halo_w: f32, halo_k: f32, chroma: f32, min_d: f32) -> vec3<f32> {
    var ar = 0.0;
    var ag = 0.0;
    var ab = 0.0;
    let dh = length(vec2<f32>(p.x - hx, p.y - hy)) / min_d;
    let hot = exp(-dh * dh * 60.0) * 1.2;
    ar += hot;
    ag += hot;
    ab += hot;
    for (var i = 1; i <= 10; i += 1) {
        if (i > ghosts) {
            break;
        }
        let f = f32(i) / max(f32(ghosts), 1.0) * dispersal;
        let gx = cx + (cx - hx) * f * 1.4;
        let gy = cy + (cy - hy) * f * 1.4;
        let r = 0.02 + 0.05 * (f32(i) / max(f32(ghosts), 1.0));
        let dg = length(vec2<f32>(p.x - gx, p.y - gy)) / min_d;
        let px = chroma * 0.004;
        let denom = 0.004 + 0.01 * r;
        ar += exp(-((max(dg - px, 0.0) - r) * (max(dg - px, 0.0) - r)) / denom) * 0.35;
        ag += exp(-((dg - r) * (dg - r)) / denom) * 0.35;
        ab += exp(-((dg + px - r) * (dg + px - r)) / denom) * 0.35;
    }
    let dc = length(vec2<f32>(p.x - cx, p.y - cy)) / min_d;
    let hd = (dc - 0.30 * (0.5 + halo_w)) / (0.12 + halo_w * 0.2 + 0.001);
    let halo = exp(-hd * hd) * halo_k;
    ar += halo;
    ag += halo * 0.9;
    ab += halo * 0.8;
    return vec3<f32>(ar, ag, ab);
}
fn fx_flare_mask_straight(lum: f32, threshold: f32) -> f32 {
    let th = clamp(threshold / 100.0, 0.0, 1.0);
    if (lum <= th) {
        return 0.0;
    }
    return clamp((lum - th) / max(1.0 - th, 0.001), 0.0, 1.0);
}
fn fx_stock_lens_flare(uv: vec2<f32>, color: vec4<f32>, p0: vec4<f32>, p1: vec4<f32>, p2: vec4<f32>, tint: vec3<f32>, res: vec2<f32>) -> vec4<f32> {
    let inten = p0.x;
    if (inten <= 0.01) {
        return color;
    }
    let w = max(res.x, 1.0);
    let h = max(res.y, 1.0);
    let iw = i32(max(res.x, 1.0));
    let ih = i32(max(res.y, 1.0));
    let pos = p0.y;
    let ghosts = i32(clamp(floor(p0.z + 0.5), 0.0, 10.0));
    let cx = w * p0.w / 100.0;
    let cy = h * p1.x / 100.0;
    let th = clamp(p1.y / 100.0, 0.0, 1.0);
    let dispersal = 0.4 + p1.z / 100.0 * 1.4;
    let halo_w = p1.w / 100.0;
    let halo_k = clamp(p2.x / 100.0, 0.0, 2.0);
    let chroma = clamp(p2.y, 0.0, 8.0);
    let streak_len = p2.z;
    let streak_k = clamp(p2.w / 100.0, 0.0, 2.0);
    // Scene-heat gate on the CPU lattice (every 16th pixel, capped):
    // matches the CPU mean structurally so the smooth gate agrees.
    var mean = 0.0;
    var n = 0.0;
    let total = iw * ih;
    for (var kk = 0; kk < 1024; kk += 1) {
        let idx = kk * 16;
        if (idx >= total) {
            break;
        }
        let sx = idx % iw;
        let sy = idx / iw;
        let s = textureLoad(src_tex, vec2<i32>(sx, sy), 0);
        mean += dot(s.rgb, vec3<f32>(0.299, 0.587, 0.114)) * s.a;
        n += 1.0;
    }
    mean /= max(n, 1.0);
    let heat = clamp((mean - th) * 4.0 + 0.5, 0.0, 1.0);
    let gate = heat * heat * (3.0 - 2.0 * heat);
    if (gate <= 0.01) {
        return color;
    }
    let t = clamp(pos / 100.0, 0.0, 1.0);
    let hx = w * (0.2 + 0.6 * t);
    let hy = h * 0.35;
    let min_d = max(min(w, h), 1.0);
    let X = uv * res - vec2<f32>(0.5);
    let k = clamp(inten / 100.0, 0.0, 2.0);
    let oa = color.a;
    let g = min(k * gate, 1.5);
    let add0 = fx_flare_add(X, hx, hy, cx, cy, ghosts, dispersal, halo_w, halo_k, chroma, min_d);
    let ar = clamp(add0.x * g * tint.r, 0.0, 1.0);
    let ag = clamp(add0.y * g * tint.g, 0.0, 1.0);
    let ab = clamp(add0.z * g * tint.b, 0.0, 1.0);
    var pr = color.r * oa + ar;
    var pg = color.g * oa + ag;
    var pb = color.b * oa + ab;
    var na = min(oa + max(ar, max(ag, ab)), 1.0);
    if (streak_k > 0.01 && streak_len > 0.5) {
        let slen = max(streak_len, 8.0);
        let taps = i32(clamp(floor(slen), 2.0, 48.0));
        var acc = vec4<f32>(0.0);
        for (var i = 0; i < 48; i += 1) {
            if (i >= taps) {
                break;
            }
            let tt = (f32(i) / max(f32(taps - 1), 1.0) - 0.5) * slen;
            let tp = vec2<f32>(X.x + tt, X.y);
            var m = 0.0;
            // Taps outside the source frame have no highlight mask on CPU;
            // analytic flare there must not self-normalize into a streak.
            if (tp.x >= 0.0 && tp.y >= 0.0 && tp.x < res.x && tp.y < res.y) {
                let s = fx_sample_cpu(tp, res);
                let addt = fx_flare_add(tp, hx, hy, cx, cy, ghosts, dispersal, halo_w, halo_k, chroma, min_d);
                let g2 = min(k * gate, 1.5);
                let at = clamp(addt * g2 * tint, vec3<f32>(0.0), vec3<f32>(1.0));
                let ns = min(s.a + max(at.x, max(at.y, at.z)), 1.0);
                if (ns > 0.0) {
                    let fr = s.rgb * s.a + at;
                    let lum = dot(fr / max(ns, 0.000001), vec3<f32>(0.299, 0.587, 0.114));
                    m = fx_flare_mask_straight(lum, 60.0) * ns;
                }
            }
            acc += vec4<f32>(m, m, m, m);
        }
        let st = acc / max(f32(taps), 1.0);
        if (st.a > 0.0) {
            let sk = streak_k * gate * 0.7;
            let ib = 1.0 / max(st.a, 0.000001);
            if (na <= 0.0) {
                let a = clamp(st.a * sk, 0.0, 1.0);
                pr = st.r * ib * a;
                pg = st.g * ib * a;
                pb = st.b * ib * a;
                na = a;
            } else {
                let ioa = 1.0 / max(na, 0.000001);
                var sr = pr * ioa;
                var sg = pg * ioa;
                var sb = pb * ioa;
                sr = 1.0 - (1.0 - sr) * (1.0 - (st.r * ib) * sk);
                sg = 1.0 - (1.0 - sg) * (1.0 - (st.g * ib) * sk);
                sb = 1.0 - (1.0 - sb) * (1.0 - (st.b * ib) * sk);
                pr = sr * na;
                pg = sg * na;
                pb = sb * na;
            }
        }
    }
    return vec4<f32>(clamp(vec3<f32>(pr, pg, pb), vec3<f32>(0.0), vec3<f32>(1.0)) / max(na, 0.000001), na);
}"#
    )
}
/// space quantization matches the CPU premultiplied-then-store math.
pub fn stock_mosaic_resample() -> ColorFilter {
    color_filter!(
        "stock_mosaic_resample",
        r#"fn fx_stock_mosaic_c(uv: vec2<f32>, color: vec4<f32>, size: f32, levels: f32, res: vec2<f32>) -> vec4<f32> {
    let n = clamp(size, 1.0, 128.0);
    let X = uv * res - vec2<f32>(0.5);
    let bx = min(floor(X.x / n) * n + n * 0.5, res.x - 1.0);
    let by = min(floor(X.y / n) * n + n * 0.5, res.y - 1.0);
    let s = fx_sample_cpu(vec2<f32>(bx, by), res);
    if (s.a <= 0.0) {
        return s;
    }
    let qn = max(levels, 2.0);
    let q = clamp(floor(s.rgb * (qn - 1.0) + vec3<f32>(0.5)) / (qn - 1.0), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(q, s.a);
}"#
    )
}

/// All resampling twins in stable order (kept out of `all_color_filters`:
/// they sample `src_tex` and only parse composed with pass bindings).
pub fn resample_filters() -> Vec<ColorFilter> {
    vec![
        displacement_resample(),
        warp_wave(),
        stock_wave_resample(),
        stock_ripple_resample(),
        stock_twirl_resample(),
        stock_bulge_resample(),
        stock_spherize_resample(),
        stock_lens_distortion_resample(),
        stock_mirror_resample(),
        stock_repeat_resample(),
        stock_offset_resample(),
        stock_pixelate_resample(),
        stock_mosaic_resample(),
        stock_chromatic_resample(),
        stock_rgb_split_resample(),
        stock_emboss_resample(),
        stock_edge_resample(),
        stock_cartoon_resample(),
        stock_halftone_resample(),
        stock_card_3d_resample(),
        stock_corner_pin_resample(),
        stock_reframe_resample(),
        stock_liquify_resample(),
        stock_streaks(),
        stock_light_rays(),
        stock_god_rays(),
        stock_lens_flare(),
        cel_shade_resample(),
        match_grade_resample(),
        inner_glow_resample(),
        inner_shadow_resample(),
        dither_filter(),
        rim_light_resample(),
        oil_paint_resample(),
        stock_directional_blur_resample(),
        stock_motion_blur_resample(),
        stock_radial_blur_resample(),
        stock_zoom_blur_resample(),
        stock_bilateral_resample(),
    ]
}

// ---------------------------------------------------------------------------
// Registry + composer
// ---------------------------------------------------------------------------

/// All color filters in stable order.
pub fn all_color_filters() -> Vec<ColorFilter> {
    vec![
        brightness_contrast(),
        tint(),
        invert(),
        custom_grade(),
        displacement(),
        chroma_key(),
        luma_key(),
        swap_color(),
        noise(),
        checkerboard(),
        gradient_ramp(),
        bloom(),
        bloom_lift(),
        exposure(),
        vibrance(),
        levels(),
        hue_saturation(),
        vignette(),
        stock_curves(),
        stock_color_balance(),
        stock_color_wheels(),
        stock_temperature_tint(),
        stock_posterize(),
        stock_threshold(),
        stock_difference_key(),
        stock_spill_suppress(),
        stock_light_leak(),
        stock_halo(),
        stock_scanlines(),
        stock_film_grain(),
        stock_fractal_noise(),
        stock_dust(),
        stock_scratches(),
        stock_flicker(),
        stock_halftone(),
        stock_solid(),
        stock_fractal_gen(),
        stock_grid(),
        stock_shapes(),
        stock_plasma(),
        stock_particles(),
        stock_saber(),
        stock_crop(),
        stock_mosaic(),
        drop_shadow_core(),
    ]
}

/// All uv filters in stable order.
pub fn all_uv_filters() -> Vec<UvFilter> {
    vec![
        perspective(),
        tiler(),
        warp(),
        stock_mirror(),
        stock_repeat(),
        stock_offset(),
        stock_wave(),
        stock_ripple(),
        stock_twirl(),
        stock_bulge(),
        stock_spherize(),
        stock_lens_distortion(),
        stock_pixelate(),
        stock_corner_pin(),
        stock_mesh_warp(),
        stock_reframe(),
        stock_liquify(),
    ]
}

/// Stitch uv remaps + color calls into one fragment-stage function.
/// `color_calls` are full WGSL statements assigning `color` (e.g.
/// `"color = fx_tint(uv, color, ...);"`); `uv_calls` assign `uv`.
pub fn compose_chain(uv_calls: &[&str], color_calls: &[&str]) -> String {
    let mut src = String::from(
        "fn apply_effects(uv_in: vec2<f32>, color_in: vec4<f32>) -> vec4<f32> {\n    var uv = uv_in;\n",
    );
    for call in uv_calls {
        src.push_str("    uv = ");
        src.push_str(call);
        src.push_str(";\n");
    }
    src.push_str("    var color = color_in;\n");
    for call in color_calls {
        src.push_str("    color = ");
        src.push_str(call);
        src.push_str(";\n");
    }
    src.push_str("    return color;\n}\n");
    src
}

/// Validate every snippet plus a representative composed chain with the
/// naga WGSL frontend (CPU-only).
pub fn validate_all() -> Result<(), String> {
    for f in all_color_filters() {
        naga::front::wgsl::parse_str(f.wgsl)
            .map_err(|e| format!("filter {} invalid: {e:?}", f.id))?;
    }
    for f in all_uv_filters() {
        naga::front::wgsl::parse_str(f.wgsl)
            .map_err(|e| format!("uv filter {} invalid: {e:?}", f.id))?;
    }
    let mut chain_src = String::new();
    for f in all_color_filters() {
        chain_src.push_str(f.wgsl);
        chain_src.push('\n');
    }
    for f in all_uv_filters() {
        chain_src.push_str(f.wgsl);
        chain_src.push('\n');
    }
    chain_src.push_str(&compose_chain(
        &[
            "fx_uv_tiler(uv, 2.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0)",
            "fx_uv_warp(uv, 30.0, 1.0)",
        ],
        &[
            "fx_tint(uv, color, vec3<f32>(0.0), vec3<f32>(1.0), 80.0)",
            "fx_exposure(uv, color, 1.0)",
            "fx_vibrance(uv, color, 30.0)",
            "fx_bloom(uv, color, vec3<f32>(0.4), 40.0)",
        ],
    ));
    naga::front::wgsl::parse_str(&chain_src)
        .map_err(|e| format!("composed chain invalid: {e:?}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_snippets_validate() {
        validate_all().expect("all WGSL filters must parse");
    }

    /// Resampling twins sample `src_tex`, so they only parse composed with
    /// the pass bindings: validate each exactly as `fx_pass` composes it
    /// (helper + twin + fragment main).
    #[test]
    fn resample_twins_parse_composed() {
        use crate::fx_pass::{FX_BINDINGS_WGSL, FX_VERT};
        let res = "vec2<f32>(u.misc.y, u.misc.z)";
        let calls = [
            ("displacement_resample", "fx_displacement_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("warp_wave", "fx_warp_wave_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_wave_resample", "fx_stock_wave_c(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, RES)"),
            ("stock_ripple_resample", "fx_stock_ripple_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_twirl_resample", "fx_stock_twirl_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_bulge_resample", "fx_stock_bulge_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_spherize_resample", "fx_stock_spherize_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_lens_distortion_resample", "fx_stock_lens_distortion_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_mirror_resample", "fx_stock_mirror_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_repeat_resample", "fx_stock_repeat_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_offset_resample", "fx_stock_offset_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_pixelate_resample", "fx_stock_pixelate_c(uv, color, u.params[0].x, RES)"),
            ("stock_mosaic_resample", "fx_stock_mosaic_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_chromatic_resample", "fx_stock_chromatic_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_rgb_split_resample", "fx_stock_rgb_split_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_emboss_resample", "fx_stock_emboss_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_edge_resample", "fx_stock_edge_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_cartoon_resample", "fx_stock_cartoon_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_halftone_resample", "fx_stock_halftone_c(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("stock_card_3d_resample", "fx_stock_card_3d_c(uv, color, u.params[0].xyz, u.params[1].xyz, u.params[2].xyz, RES)"),
            ("stock_corner_pin_resample", "fx_stock_corner_pin_c(uv, color, u.params[0].xyz, u.params[1].xyz, u.params[2].xyz, RES)"),
            ("stock_reframe_resample", "fx_stock_reframe_c(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, RES)"),
            ("stock_liquify_resample", "fx_stock_liquify_c(uv, color, u.params[0].xy, u.params[0].z, u.params[0].w, u.params[1].x, RES)"),
            ("stock_streaks", "fx_stock_streaks(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, RES)"),
            ("stock_light_rays", "fx_stock_light_rays(uv, color, u.params[0], u.params[1], u.params[2], u.colors[0].rgb, RES)"),
            ("stock_god_rays", "fx_stock_god_rays(uv, color, u.params[0], u.params[1], u.params[2], u.colors[0].rgb, RES)"),
            ("stock_lens_flare", "fx_stock_lens_flare(uv, color, u.params[0], u.params[1], u.params[2], u.colors[0].rgb, RES)"),
            ("cel_shade_resample", "fx_cel_shade(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, u.params[0].w, u.colors[0].rgb, u.params[1].x, u.colors[1].rgb, u.params[1].y, RES)"),
            ("match_grade_resample", "fx_match_grade(uv, color, u.params[0].x, u.colors[0].rgb, u.colors[1].rgb, u.colors[2].rgb, u.colors[3].rgb, vec3<f32>(u.params[0].y, u.params[0].z, u.params[0].w), vec3<f32>(u.params[1].x, u.params[1].y, u.params[1].z), 0.0)"),
            ("inner_glow_resample", "fx_inner_glow(uv, color, u.params[0].x, u.params[0].y, u.colors[0].rgb, u.params[0].z, RES)"),
            ("inner_shadow_resample", "fx_inner_shadow(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, u.params[0].w, u.params[1].x, u.colors[0].rgb, u.params[1].y, RES)"),
            ("dither_filter", "fx_dither(uv, color, u.params[0].x, u.params[0].y, RES)"),
            ("rim_light_resample", "fx_rim_light(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, u.colors[0].rgb, u.params[1].x, u.params[0].w, RES)"),
            ("oil_paint_resample", "fx_oil_paint(uv, color, u.params[0].x, u.params[0].y, RES)"),
        ];
        let twins = resample_filters();
        let by_id: std::collections::HashMap<&str, &str> =
            twins.iter().map(|f| (f.id, f.wgsl)).collect();
        for (id, call) in calls {
            let wgsl = by_id
                .get(id)
                .unwrap_or_else(|| panic!("no resample twin {id}"));
            let call = call.replace("RES", res);
            let src = format!(
                "{FX_VERT}\n{FX_BINDINGS_WGSL}\n{FX_RESAMPLE_WGSL}\n{wgsl}\n@fragment\nfn fs_main(in: VsOut) -> @location(0) vec4<f32> {{\n    var uv = in.uv;\n    var color = textureSample(src_tex, src_sampler, uv);\n    color = {call};\n    return color;\n}}\n"
            );
            naga::front::wgsl::parse_str(&src)
                .unwrap_or_else(|e| panic!("resample twin {id} invalid: {e:?}"));
        }
    }

    #[test]
    fn registry_covers_effect_types() {
        let ids: Vec<&str> = all_color_filters().iter().map(|f| f.id).collect();
        for want in [
            "brightness_contrast",
            "tint",
            "invert",
            "custom_grade",
            "displacement",
            "chroma_key",
            "luma_key",
            "noise",
            "checkerboard",
            "gradient_ramp",
            "bloom",
            "exposure",
            "vibrance",
            "levels",
            "hue_saturation",
            "vignette",
            "stock_curves",
            "stock_color_balance",
            "stock_color_wheels",
            "stock_temperature_tint",
            "stock_posterize",
            "stock_threshold",
            "stock_difference_key",
            "stock_spill_suppress",
            "stock_light_leak",
            "stock_scanlines",
            "stock_film_grain",
            "stock_fractal_noise",
            "stock_dust",
            "stock_scratches",
            "stock_flicker",
            "stock_halftone",
            "stock_solid",
            "stock_fractal_gen",
            "stock_grid",
            "stock_shapes",
            "stock_plasma",
            "stock_particles",
            "stock_crop",
            "stock_mosaic",
            "drop_shadow_core",
        ] {
            assert!(ids.contains(&want), "missing {want}");
        }
        let uids: Vec<&str> = all_uv_filters().iter().map(|f| f.id).collect();
        for want in [
            "perspective",
            "tiler",
            "warp",
            "stock_mirror",
            "stock_repeat",
            "stock_offset",
            "stock_wave",
            "stock_ripple",
            "stock_twirl",
            "stock_bulge",
            "stock_spherize",
            "stock_lens_distortion",
            "stock_pixelate",
            "stock_corner_pin",
            "stock_mesh_warp",
            "stock_reframe",
            "stock_liquify",
        ] {
            assert!(uids.contains(&want), "missing {want}");
        }
    }

    #[test]
    fn composer_emits_ordered_chain() {
        let src = compose_chain(
            &["fx_uv_tiler(uv, 2.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0)"],
            &["fx_exposure(uv, color, 1.0)"],
        );
        let uv_pos = src.find("fx_uv_tiler").unwrap();
        let col_pos = src.find("fx_exposure").unwrap();
        assert!(uv_pos < col_pos);
        naga::front::wgsl::parse_str(&format!("{}\n{}\n{src}", tiler().wgsl, exposure().wgsl))
            .expect("chain parses");
    }

    #[test]
    fn advanced_tiler_wgsl_variants_parse() {
        let modes = [0.0, 1.0, 2.0, 3.0]; // Grid, Radial, Hex, Triangle
        let shapes = [0.0, 1.0, 2.0, 3.0, 4.0]; // Square, Diamond, Circle, Triangle, Hexagon
        for mode in modes {
            for shape in shapes {
                let call = format!(
                    "fx_uv_tiler(uv, 4.0, 4.0, {mode:.1}, 1.0, 0.1, 0.2, {shape:.1}, 42.0, 75.0)"
                );
                let chain = compose_chain(&[&call], &[]);
                let full = format!("{}\n{chain}", tiler().wgsl);
                naga::front::wgsl::parse_str(&full)
                    .unwrap_or_else(|e| panic!("failed for mode={mode} shape={shape}: {e:?}"));
            }
        }
    }
}
