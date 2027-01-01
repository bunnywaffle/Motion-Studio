use super::buffer::FloatBuf;
use super::pixel::{gradient_axis, sample_fill_gradient, Px};
use super::stock::apply_stock;
use compositor::EvaluatedEffectType;
use image::RgbaImage;
use project::Color;
use std::collections::HashMap;
use std::sync::Arc;

// Effect application on pixmaps
// ---------------------------------------------------------------------------

/// Frame context for raster effects.
pub struct RasterFx {
    pub time_s: f32,
    pub frame: i64,
    pub res_w: f32,
    pub res_h: f32,
    pub duration_s: f32,
    /// Full per-pixel Shader Lab when false (paused); probe wash when true.
    pub playing: bool,
}

/// Apply one evaluated effect to every pixel of `buf` (local coords).
/// `base_w/h` are the unscaled content dims for uv mapping.
pub fn apply_effect_pixels(
    buf: &mut FloatBuf,
    base_w: f32,
    base_h: f32,
    fx: &EvaluatedEffectType,
    ctx: &RasterFx,
) {
    let _w = buf.w as f32;
    let _h = buf.h as f32;
    match fx {
        EvaluatedEffectType::Checkerboard {
            size,
            color_a,
            color_b,
        } => {
            let s = (*size).max(2.0);
            super::stock::with_content(buf, |buf| {
                let (w, h) = (buf.w as f32, buf.h as f32);
                for y in 0..buf.h {
                    for x in 0..buf.w {
                        // Local-px cells (scale-aware via base mapping below).
                        let lx = x as f32 / w * base_w;
                        let ly = y as f32 / h * base_h;
                        let cell = ((lx / s).floor() + (ly / s).floor()) as i32;
                        let c = if cell & 1 == 0 { *color_a } else { *color_b };
                        let dst = buf.get(x as i32, y as i32);
                        if dst.a > 0.0 {
                            buf.put(
                                x as i32,
                                y as i32,
                                Px {
                                    r: c.r * dst.a,
                                    g: c.g * dst.a,
                                    b: c.b * dst.a,
                                    a: dst.a,
                                },
                            );
                        }
                    }
                }
            });
        }
        EvaluatedEffectType::GradientRamp {
            gradient,
            center_x,
            center_y,
            radius,
            dither,
            fill_alpha,
        } => {
            let axis = gradient_axis(base_w, base_h, gradient.angle);
            // Animatable radial geometry: center (% of box) + radius (%
            // of half-diagonal). Linear/Angular keep the shared axis path.
            let radial = matches!(
                gradient.gradient_type,
                project::GradientType::Radial | project::GradientType::Angular
            );
            let rcx = base_w * (center_x / 100.0).clamp(0.0, 1.0);
            let rcy = base_h * (center_y / 100.0).clamp(0.0, 1.0);
            let rmax = (base_w * base_w + base_h * base_h).sqrt()
                * 0.5
                * (radius / 71.0).clamp(0.02, 3.0).max(1e-3);
            let dk = (dither / 100.0).clamp(0.0, 1.0) / 255.0 * 2.0;
            let (pp, cw, ch) = (buf.pad, buf.cw(), buf.ch());
            let (w, h) = (cw as f32, ch as f32);
            for y in pp..pp + ch {
                for x in pp..pp + cw {
                    let dst = buf.get(x as i32, y as i32);
                    if !fill_alpha && dst.a <= 0.0 {
                        continue;
                    }
                    let lx = (x - pp) as f32 / w * base_w;
                    let ly = (y - pp) as f32 / h * base_h;
                    let mut c = if radial {
                        let dx = lx - rcx;
                        let dy = ly - rcy;
                        let t = if matches!(gradient.gradient_type, project::GradientType::Radial) {
                            (dx * dx + dy * dy).sqrt() / rmax
                        } else {
                            let a = dy.atan2(dx) - gradient.angle.to_radians();
                            let two_pi = std::f32::consts::TAU;
                            ((a % two_pi + two_pi) % two_pi) / two_pi
                        };
                        gradient.sample(t.clamp(0.0, 1.0))
                    } else {
                        sample_fill_gradient(gradient, lx, ly, axis)
                    };
                    // Fill Alpha writes the ramp's own alpha (straight
                    // color + stop alpha); off keeps dest alpha and tint
                    // is clipped to the existing coverage.
                    let a = if *fill_alpha { c.a } else { dst.a };
                    // IGN dither against 8-bit banding on smooth ramps.
                    if dk > 0.0001 {
                        let n = (super::stock::hash2((x - pp) as f32, (y - pp) as f32, 11.0) - 0.5)
                            * dk;
                        c = Color::rgba(
                            (c.r + n).clamp(0.0, 1.0),
                            (c.g + n).clamp(0.0, 1.0),
                            (c.b + n).clamp(0.0, 1.0),
                            c.a,
                        );
                    }
                    buf.put(
                        x as i32,
                        y as i32,
                        Px {
                            r: c.r * a,
                            g: c.g * a,
                            b: c.b * a,
                            a,
                        },
                    );
                }
            }
        }
        EvaluatedEffectType::Tiler {
            tiles_x,
            tiles_y,
            mode,
            mirror,
            offset_x,
            offset_y,
            cell,
            seed,
            amount,
        } => {
            let tx = (*tiles_x).clamp(1.0, 64.0).floor().max(1.0);
            let ty = (*tiles_y).clamp(1.0, 64.0).floor().max(1.0);
            let off_x = *offset_x;
            let off_y = *offset_y;
            let amt = (*amount / 100.0).clamp(0.0, 1.0);
            let src = buf.px.clone();
            let sw = buf.w;
            let (pp, cw, ch) = (buf.pad, buf.cw(), buf.ch());
            let w_f = cw.max(1) as f32;
            let h_f = ch.max(1) as f32;

            for y in pp..pp + ch {
                for x in pp..pp + cw {
                    let u = (x - pp) as f32 / w_f;
                    let v = (y - pp) as f32 / h_f;

                    let (cell_id_x, cell_id_y, mut local_u, mut local_v) = match mode {
                        project::TileMode::Radial => {
                            let cx = u - 0.5;
                            let cy = v - 0.5;
                            let radius = (cx * cx + cy * cy).sqrt() * 2.0;
                            let phi = cy.atan2(cx);
                            let ang = phi / (2.0 * std::f32::consts::PI) + 0.5;
                            let px = ang * tx + off_x;
                            let py = radius * ty + off_y;
                            (px.floor(), py.floor(), px.fract(), py.fract())
                        }
                        project::TileMode::Hex => {
                            let r3 = 1.7320508_f32;
                            let px = (u + off_x) * tx;
                            let py = (v + off_y) * ty * r3;
                            let rx = 1.0_f32;
                            let ry = r3;
                            let hx = rx * 0.5;
                            let hy = ry * 0.5;
                            let ax = px - rx * (px / rx).floor();
                            let ay = py - ry * (py / ry).floor();
                            let bx = (px - hx) - rx * ((px - hx) / rx).floor();
                            let by = (py - hy) - ry * ((py - hy) / ry).floor();
                            let pa_x = ax - hx;
                            let pa_y = ay - hy;
                            let pb_x = bx - hx;
                            let pb_y = by - hy;
                            if pa_x * pa_x + pa_y * pa_y < pb_x * pb_x + pb_y * pb_y {
                                (
                                    (px / rx).floor(),
                                    (py / ry).floor(),
                                    pa_x / rx + 0.5,
                                    pa_y / ry + 0.5,
                                )
                            } else {
                                (
                                    ((px - hx) / rx).floor() + 0.5,
                                    ((py - hy) / ry).floor() + 0.5,
                                    pb_x / rx + 0.5,
                                    pb_y / ry + 0.5,
                                )
                            }
                        }
                        project::TileMode::Triangle => {
                            let px = u * tx + off_x;
                            let py = v * ty + off_y;
                            let qx = px.floor();
                            let qy = py.floor();
                            let mut fx = px.fract();
                            let mut fy = py.fract();
                            let mut tid_x = qx * 2.0;
                            if fx + fy > 1.0 {
                                tid_x += 1.0;
                                fx = 1.0 - fx;
                                fy = 1.0 - fy;
                            }
                            (tid_x, qy, fx, fy)
                        }
                        project::TileMode::Grid => {
                            let px = u * tx + off_x;
                            let py = v * ty + off_y;
                            (px.floor(), py.floor(), px.fract(), py.fract())
                        }
                    };

                    if *mirror {
                        let ix = (cell_id_x.abs() as i64) % 2;
                        let iy = (cell_id_y.abs() as i64) % 2;
                        if ix == 1 {
                            local_u = 1.0 - local_u;
                        }
                        if iy == 1 {
                            local_v = 1.0 - local_v;
                        }
                    }

                    let cell_u = local_u;
                    let cell_v = local_v;
                    let mut sample_u = local_u;
                    let mut sample_v = local_v;

                    if amt > 0.0 {
                        let hash22 = |px: f32, py: f32, s: f32| -> (f32, f32) {
                            let f = |val: f32| val - val.floor();
                            let dot = |ax: f32, ay: f32, az: f32, bx: f32, by: f32, bz: f32| {
                                ax * bx + ay * by + az * bz
                            };
                            let p3_x = f(px * 443.897 + s * 19.19);
                            let p3_y = f(py * 441.423 + s * 7.31);
                            let p3_z = f(px * 437.195 + s * 13.73);
                            let d = dot(p3_x, p3_y, p3_z, p3_y + 19.19, p3_z + 19.19, p3_x + 19.19);
                            (f((p3_x + p3_y) * d), f((p3_x + p3_z) * d))
                        };

                        let (rnd1_x, rnd1_y) = hash22(cell_id_x, cell_id_y, *seed);
                        let (rnd2_x, rnd2_y) =
                            hash22(cell_id_y + 13.37, cell_id_x + 73.31, *seed + 31.0);

                        let mut qx = local_u - 0.5;
                        let mut qy = local_v - 0.5;
                        let rot = (rnd1_x - 0.5) * std::f32::consts::TAU * amt;
                        let cos_r = rot.cos();
                        let sin_r = rot.sin();
                        let n_qx = qx * cos_r - qy * sin_r;
                        let n_qy = qx * sin_r + qy * cos_r;
                        qx = n_qx;
                        qy = n_qy;

                        if amt >= 0.5 && rnd1_y > 0.5 {
                            qx = -qx;
                        }

                        let jit_x = (rnd2_x - 0.5) * amt * 0.5;
                        let jit_y = (rnd2_y - 0.5) * amt * 0.5;
                        sample_u = (qx + 0.5 + jit_x).fract();
                        sample_v = (qy + 0.5 + jit_y).fract();
                        if sample_u < 0.0 {
                            sample_u += 1.0;
                        }
                        if sample_v < 0.0 {
                            sample_v += 1.0;
                        }
                    }

                    let qx = cell_u - 0.5;
                    let qy = cell_v - 0.5;
                    let inside = match cell {
                        project::TileCell::Square => qx.abs() <= 0.5 && qy.abs() <= 0.5,
                        project::TileCell::Diamond => (qx.abs() + qy.abs()) <= 0.5,
                        project::TileCell::Circle => (qx * qx + qy * qy).sqrt() <= 0.5,
                        project::TileCell::Triangle => {
                            qy >= -0.35 && (qx.abs() * 1.7320508 + qy) <= 0.5
                        }
                        project::TileCell::Hexagon => {
                            qx.abs() <= 0.45 && (qx.abs() * 0.5 + qy.abs() * 0.8660254) <= 0.45
                        }
                    };

                    let idx = (y * sw + x) as usize;
                    if !inside {
                        buf.px[idx] = Px::clear();
                    } else {
                        let sx = ((sample_u.clamp(0.0, 1.0) * (cw as f32 - 1.0)).round() as u32)
                            .min(cw - 1)
                            + pp;
                        let sy = ((sample_v.clamp(0.0, 1.0) * (ch as f32 - 1.0)).round() as u32)
                            .min(ch - 1)
                            + pp;
                        buf.px[idx] = src[(sy * sw + sx) as usize];
                    }
                }
            }
        }
        EvaluatedEffectType::Warp {
            amount,
            scale,
            cols,
            rows,
            pins,
        } => {
            let amp = (*amount / 100.0 * base_w.min(base_h) * 0.25).clamp(0.0, 200.0);
            if amp >= 0.25 {
                let freq = (*scale).clamp(0.1, 10.0) * 0.05;
                let src = buf.px.clone();
                let padf = buf.pad as f32;
                for y in 0..buf.h {
                    for x in 0..buf.w {
                        let cx = x as f32 - padf;
                        let cy = y as f32 - padf;
                        let ox = ((cy * freq).sin() * amp) as i32;
                        let oy = ((cx * freq * 1.3 + 1.7).sin() * amp) as i32;
                        let sx = (x as i32 + ox).clamp(0, buf.w as i32 - 1);
                        let sy = (y as i32 + oy).clamp(0, buf.h as i32 - 1);
                        buf.px[(y * buf.w + x) as usize] =
                            src[(sy as u32 * buf.w + sx as u32) as usize];
                    }
                }
            }
            // Pin lattice (AE Mesh Warp): backward-mapped bilinear offsets.
            // Content-normalized (the buffer may carry effect padding).
            if pins.iter().any(|p| !p.is_identity()) {
                let (bw, bh) = (base_w.max(1.0), base_h.max(1.0));
                let (ox0, oy0) = ((buf.w as f32 - bw) / 2.0, (buf.h as f32 - bh) / 2.0);
                let (gc, gr) = project::warp::grid_dims(*cols, *rows);
                let src = buf.px.clone();
                let snap = FloatBuf {
                    w: buf.w,
                    h: buf.h,
                    px: src,
                    pad: buf.pad,
                };
                for y in 0..buf.h {
                    for x in 0..buf.w {
                        let (ox, oy) = project::warp::sample_offset(
                            pins,
                            gc,
                            gr,
                            (x as f32 - ox0) / bw,
                            (y as f32 - oy0) / bh,
                        );
                        if ox.abs() < 1e-6 && oy.abs() < 1e-6 {
                            continue;
                        }
                        buf.px[(y * buf.w + x) as usize] =
                            snap.sample(x as f32 - ox, y as f32 - oy);
                    }
                }
            }
        }
        EvaluatedEffectType::Puppet {
            expansion,
            stiffness,
            pins,
        } => {
            // Puppet warp: backward-mapped IDW offsets. Pins live in
            // layer px over the content box (the buffer may carry effect
            // padding); unpinned areas sample themselves.
            if pins.iter().any(|p| p.dx != 0.0 || p.dy != 0.0) {
                let (bw, bh) = (base_w.max(1.0), base_h.max(1.0));
                let (ox0, oy0) = ((buf.w as f32 - bw) / 2.0, (buf.h as f32 - bh) / 2.0);
                let src = buf.px.clone();
                let snap = FloatBuf {
                    w: buf.w,
                    h: buf.h,
                    px: src,
                    pad: buf.pad,
                };
                for y in 0..buf.h {
                    for x in 0..buf.w {
                        let (ox, oy) = project::puppet::sample_offset(
                            pins,
                            *stiffness,
                            *expansion,
                            x as f32 - ox0,
                            y as f32 - oy0,
                        );
                        if ox.abs() < 1e-6 && oy.abs() < 1e-6 {
                            continue;
                        }
                        buf.px[(y * buf.w + x) as usize] =
                            snap.sample(x as f32 - ox, y as f32 - oy);
                    }
                }
            }
        }
        EvaluatedEffectType::Perspective { .. } => {
            // Perspective skew folds into the blit map (affine).
        }
        EvaluatedEffectType::DisplacementMap {
            max_horizontal,
            max_vertical,
            source_mode,
            channel_h,
            channel_v,
            map_scale,
            wrap,
            evolution,
        } => {
            apply_displacement_full(
                buf,
                DisplacementArgs {
                    max_horizontal: *max_horizontal,
                    max_vertical: *max_vertical,
                    source_mode: *source_mode,
                    channel_h: *channel_h,
                    channel_v: *channel_v,
                    map_scale: *map_scale,
                    wrap: *wrap,
                    evolution: *evolution,
                    time_s: ctx.time_s,
                },
            );
        }
        EvaluatedEffectType::NoiseGenerator { amount, monochrome } => {
            // Time-seeded per frame so grain crawls during playback
            // (the `process_color` twin is the static fallback).
            apply_animated_noise(buf, *amount, *monochrome, ctx.frame);
        }
        EvaluatedEffectType::Sharpen { amount, radius } => {
            apply_sharpen(buf, *amount, *radius);
        }
        EvaluatedEffectType::CelShading {
            levels,
            edge,
            highlight_intensity,
            shadow_intensity,
            highlight_tint,
            highlight_tint_amount,
            shadow_tint,
            shadow_tint_amount,
        } => {
            super::stock::with_content(buf, |b| {
                apply_cel_shade(
                    b,
                    *levels,
                    *edge,
                    *highlight_intensity,
                    *shadow_intensity,
                    (*highlight_tint, *highlight_tint_amount),
                    (*shadow_tint, *shadow_tint_amount),
                )
            });
        }
        EvaluatedEffectType::OilPaint { radius, amount } => {
            super::stock::with_content(buf, |b| apply_oil_paint(b, *radius, *amount));
        }
        EvaluatedEffectType::InnerGlow {
            size,
            intensity,
            color,
            blend,
        } => {
            super::stock::with_content(buf, |b| {
                apply_inner_glow(b, *size, *intensity, *color, *blend)
            });
        }
        EvaluatedEffectType::InnerShadow {
            distance,
            angle,
            size,
            smoothness,
            intensity,
            color,
            blend,
        } => {
            super::stock::with_content(buf, |b| {
                apply_inner_shadow(
                    b,
                    *distance,
                    *angle,
                    *size,
                    *smoothness,
                    *intensity,
                    *color,
                    *blend,
                )
            });
        }
        EvaluatedEffectType::Dither { amount, levels } => {
            super::stock::with_content(buf, |b| apply_dither(b, *amount, *levels));
        }
        EvaluatedEffectType::RimLight {
            mode,
            direction,
            width,
            color,
            intensity,
            blend,
        } => {
            let directional = matches!(mode, project::RimMode::Directional);
            super::stock::with_content(buf, |b| {
                apply_rim_light(
                    b,
                    directional,
                    *direction,
                    *width,
                    *color,
                    *intensity,
                    *blend,
                )
            });
        }
        EvaluatedEffectType::MatchColor {
            amount,
            ref_shadow,
            ref_mid,
            ref_high,
            src_shadow,
            src_mid,
            src_high,
            ..
        } => {
            let refz = ZoneAvgs {
                shadow: [ref_shadow.r, ref_shadow.g, ref_shadow.b],
                mid: [ref_mid.r, ref_mid.g, ref_mid.b],
                high: [ref_high.r, ref_high.g, ref_high.b],
            };
            let src = ZoneAvgs {
                shadow: [src_shadow.r, src_shadow.g, src_shadow.b],
                mid: [src_mid.r, src_mid.g, src_mid.b],
                high: [src_high.r, src_high.g, src_high.b],
            };
            apply_match_grade(buf, &refz, &src, *amount, false);
        }
        EvaluatedEffectType::MatchLight {
            amount,
            ref_shadow,
            ref_mid,
            ref_high,
            src_shadow,
            src_mid,
            src_high,
            ..
        } => {
            let refz = ZoneAvgs {
                shadow: [ref_shadow.r, ref_shadow.g, ref_shadow.b],
                mid: [ref_mid.r, ref_mid.g, ref_mid.b],
                high: [ref_high.r, ref_high.g, ref_high.b],
            };
            let src = ZoneAvgs {
                shadow: [src_shadow.r, src_shadow.g, src_shadow.b],
                mid: [src_mid.r, src_mid.g, src_mid.b],
                high: [src_high.r, src_high.g, src_high.b],
            };
            apply_match_grade(buf, &refz, &src, *amount, true);
        }
        EvaluatedEffectType::Curves { curve } => {
            apply_tone_curve(buf, curve);
        }
        EvaluatedEffectType::TrimPath { .. }
        | EvaluatedEffectType::SinePath { .. }
        | EvaluatedEffectType::InstancePath { .. } => {
            // Vector-domain: applied pre-flatten at shape raster /
            // content dispatch, never per-pixel.
        }
        EvaluatedEffectType::Vignette { amount, softness } => {
            super::stock::with_content(buf, |b| apply_vignette(b, *amount, *softness));
        }
        EvaluatedEffectType::GlslShader { .. }
        | EvaluatedEffectType::GaussianBlur { .. }
        | EvaluatedEffectType::BrightnessContrast { .. }
        | EvaluatedEffectType::Tint { .. }
        | EvaluatedEffectType::Invert { .. }
        | EvaluatedEffectType::DropShadow { .. }
        | EvaluatedEffectType::ChromaKey { .. }
        | EvaluatedEffectType::LumaKey { .. }
        | EvaluatedEffectType::SwapColor { .. }
        | EvaluatedEffectType::Bloom { .. }
        | EvaluatedEffectType::Exposure { .. }
        | EvaluatedEffectType::Levels { .. }
        | EvaluatedEffectType::HueSaturation { .. }
        | EvaluatedEffectType::Vibrance { .. } => {
            // Per-pixel color math shared with the CPU pipeline
            // (premultiplied out, so keying alpha applies).
            for p in buf.px.iter_mut() {
                if p.a <= 0.0 {
                    continue;
                }
                let c = fx_process_pixel(fx, p.to_color());
                *p = Px::from_color(c);
            }
        }
        EvaluatedEffectType::ShaderLab { values, prog, .. } => {
            match prog {
                Some(p) if !ctx.playing => {
                    use project::shader_interp::{eval_prog, PreviewEnv};
                    let env = PreviewEnv {
                        values: values.clone(),
                        time: ctx.time_s,
                        frame: ctx.frame as f32,
                        duration: ctx.duration_s,
                        resolution: (ctx.res_w, ctx.res_h),
                    };
                    let (eval_w, eval_h) = {
                        let max_w = 320u32;
                        let max_h = 180u32;
                        if buf.w <= max_w && buf.h <= max_h {
                            (buf.w, buf.h)
                        } else {
                            let sx = max_w as f32 / buf.w as f32;
                            let sy = max_h as f32 / buf.h as f32;
                            let s = sx.min(sy);
                            (
                                (buf.w as f32 * s).max(1.0) as u32,
                                (buf.h as f32 * s).max(1.0) as u32,
                            )
                        }
                    };
                    if eval_w < buf.w || eval_h < buf.h {
                        let bx = buf.w as f32 / eval_w as f32;
                        let by = buf.h as f32 / eval_h as f32;
                        let mut small = FloatBuf::clear(eval_w, eval_h);
                        for ey in 0..eval_h {
                            for ex in 0..eval_w {
                                let sx = (ex as f32 + 0.5) * bx;
                                let sy = (ey as f32 + 0.5) * by;
                                small.px[(ey * eval_w + ex) as usize] =
                                    buf.sample(sx - 0.5, sy - 0.5);
                            }
                        }
                        for ey in 0..eval_h {
                            for ex in 0..eval_w {
                                let idx = (ey * eval_w + ex) as usize;
                                if small.px[idx].a <= 0.0 {
                                    continue;
                                }
                                let uv = (
                                    (ex as f32 + 0.5) / eval_w as f32,
                                    (ey as f32 + 0.5) / eval_h as f32,
                                );
                                let c = small.px[idx].to_color();
                                if let Ok([r, g, b, a]) = eval_prog(p, &env, uv, c) {
                                    small.px[idx] = Px {
                                        r: r.clamp(0.0, 1.0),
                                        g: g.clamp(0.0, 1.0),
                                        b: b.clamp(0.0, 1.0),
                                        a: (a * c.a).clamp(0.0, 1.0),
                                    };
                                }
                            }
                        }
                        for y in 0..buf.h {
                            for x in 0..buf.w {
                                if buf.px[(y * buf.w + x) as usize].a <= 0.0 {
                                    continue;
                                }
                                let sx = (x as f32 + 0.5) / buf.w as f32 * eval_w as f32 - 0.5;
                                let sy = (y as f32 + 0.5) / buf.h as f32 * eval_h as f32 - 0.5;
                                buf.px[(y * buf.w + x) as usize] = small.sample(sx, sy);
                            }
                        }
                    } else {
                        for y in 0..buf.h {
                            for x in 0..buf.w {
                                let idx = (y * buf.w + x) as usize;
                                if buf.px[idx].a <= 0.0 {
                                    continue;
                                }
                                let uv = (
                                    (x as f32 + 0.5) / buf.w as f32,
                                    (y as f32 + 0.5) / buf.h as f32,
                                );
                                let c = buf.px[idx].to_color();
                                if let Ok([r, g, b, a]) = eval_prog(p, &env, uv, c) {
                                    buf.px[idx] = Px {
                                        r: r.clamp(0.0, 1.0),
                                        g: g.clamp(0.0, 1.0),
                                        b: b.clamp(0.0, 1.0),
                                        a: (a * c.a).clamp(0.0, 1.0),
                                    };
                                }
                            }
                        }
                    }
                }
                Some(p) => {
                    // Playback: cheap probe wash in the grade direction.
                    use project::shader_interp::{eval_prog, PreviewEnv};
                    let env = PreviewEnv {
                        values: values.clone(),
                        time: ctx.time_s,
                        frame: ctx.frame as f32,
                        duration: ctx.duration_s,
                        resolution: (ctx.res_w, ctx.res_h),
                    };
                    let probe = Color::rgba(0.5, 0.5, 0.5, 1.0);
                    if let Ok([r, g, b, _]) = eval_prog(p, &env, (0.5, 0.5), probe) {
                        let lift = Px {
                            r: (r - 0.5) * 0.5,
                            g: (g - 0.5) * 0.5,
                            b: (b - 0.5) * 0.5,
                            a: 0.0,
                        };
                        if lift.r.abs() + lift.g.abs() + lift.b.abs() > 0.02 {
                            for p in buf.px.iter_mut() {
                                if p.a > 0.0 {
                                    p.r = (p.r + lift.r).clamp(0.0, 1.0);
                                    p.g = (p.g + lift.g).clamp(0.0, 1.0);
                                    p.b = (p.b + lift.b).clamp(0.0, 1.0);
                                }
                            }
                        }
                    }
                }
                None => {}
            }
        }
        EvaluatedEffectType::TextOutline { .. }
        | EvaluatedEffectType::TextBevel { .. }
        | EvaluatedEffectType::TextSplitAnimator { .. }
        | EvaluatedEffectType::OuterGlow { .. } => {
            // Resolved inside the text/blit rasterizer.
        }
        EvaluatedEffectType::Stock {
            plugin,
            params,
            colors,
        } => {
            apply_stock(buf, *plugin, params, colors, ctx);
        }
        // Node graphs are intercepted by the caller (the graph resource is
        // carried on EvaluatedEffect, not the param struct) — never hits
        // this arm with a graph present.
        EvaluatedEffectType::NodeGraph {} => {}
    }
}

/// Per-pixel node-graph effect: Content = each pixel color, factor 0 (no
/// layer factor plumbing on per-pixel effects).
pub fn apply_graph_effect_pixels(buf: &mut FloatBuf, eff: &compositor::EvaluatedEffect) {
    let Some(graph) = &eff.graph else {
        return;
    };
    for p in buf.px.iter_mut() {
        if p.a <= 0.0 {
            continue;
        }
        let c = p.to_color();
        let [r, g, b, a] = graph.evaluate_color(c.r, c.g, c.b, c.a, 0.0, &|_, _| 0.0);
        *p = Px::from_color(Color::rgba(r, g, b, a));
    }
}

fn fx_process_pixel(fx: &EvaluatedEffectType, c: Color) -> Color {
    fx.process_color(c)
}

/// Film-style animated grain in place, seeded per frame so it crawls
/// during playback instead of sitting static.
pub fn apply_animated_noise(buf: &mut FloatBuf, amount: f32, monochrome: bool, frame: i64) {
    let k = (amount / 100.0).clamp(0.0, 1.0);
    if k <= 0.001 {
        return;
    }
    let seed = (frame as f32 + 1.0) * 0.6180339;
    let padf = buf.pad as f32;
    for y in 0..buf.h {
        for x in 0..buf.w {
            let idx = (y * buf.w + x) as usize;
            let p = &mut buf.px[idx];
            if p.a <= 0.0 {
                continue;
            }
            let (x, y) = (x as f32 - padf, y as f32 - padf);
            // Deterministic per-pixel, per-frame hash in [0, 1).
            let h1 = ((x * 12.9898 + y * 78.233 + seed * 45.164).sin() * 43_758.547).fract();
            if monochrome {
                let n = (h1 - 0.5) * k;
                p.r = (p.r + n).clamp(0.0, 1.0);
                p.g = (p.g + n).clamp(0.0, 1.0);
                p.b = (p.b + n).clamp(0.0, 1.0);
            } else {
                let h2 = ((x * 39.346 + y * 11.135 + seed * 93.422).sin() * 24_634.635).fract();
                let h3 = ((x * 73.156 + y * 5.317 + seed * 17.123).sin() * 56_445.234).fract();
                p.r = (p.r + (h1 - 0.5) * k).clamp(0.0, 1.0);
                p.g = (p.g + (h2 - 0.5) * k).clamp(0.0, 1.0);
                p.b = (p.b + (h3 - 0.5) * k).clamp(0.0, 1.0);
            }
        }
    }
}

/// Legacy self-luminance entry point (kept for callers/tests).
pub fn apply_displacement(buf: &mut FloatBuf, max_horizontal: f32, max_vertical: f32) {
    apply_displacement_full(
        buf,
        DisplacementArgs {
            max_horizontal,
            max_vertical,
            source_mode: 0.0,
            channel_h: 4.0,
            channel_v: 4.0,
            map_scale: 1.0,
            wrap: 0.0,
            evolution: 0.0,
            time_s: 0.0,
        },
    );
}

/// Channel selector: 0..2 = R/G/B, 3 = alpha, 4+ = luminance.
fn displace_channel(p: &super::pixel::Px, sel: f32) -> f32 {
    let ia = 1.0 / p.a.max(1e-6);
    match sel.round().clamp(0.0, 4.0) as i32 {
        0 => (p.r * ia).clamp(0.0, 1.0),
        1 => (p.g * ia).clamp(0.0, 1.0),
        2 => (p.b * ia).clamp(0.0, 1.0),
        3 => p.a.clamp(0.0, 1.0),
        _ => ((0.299 * p.r + 0.587 * p.g + 0.114 * p.b) * ia).clamp(0.0, 1.0),
    }
}

/// Full displacement: per-axis channel select, map scale, wrap mode and a
/// procedural-noise map source (Evolution + frame clock). `source_mode`
/// 0 = self, 1 = noise; specific-layer / image-file maps need a string
/// param kind + comp-graph ordering (follow-up — no dead params shipped).
/// `wrap`: 0 = clamp (bilinear edge), 1 = repeat, 2 = mirror.
pub struct DisplacementArgs {
    pub max_horizontal: f32,
    pub max_vertical: f32,
    pub source_mode: f32,
    pub channel_h: f32,
    pub channel_v: f32,
    pub map_scale: f32,
    pub wrap: f32,
    pub evolution: f32,
    pub time_s: f32,
}

pub fn apply_displacement_full(buf: &mut FloatBuf, args: DisplacementArgs) {
    let DisplacementArgs {
        max_horizontal,
        max_vertical,
        source_mode,
        channel_h,
        channel_v,
        map_scale,
        wrap,
        evolution,
        time_s,
    } = args;
    if max_horizontal.abs() < 0.05 && max_vertical.abs() < 0.05 {
        return;
    }
    if buf.w == 0 || buf.h == 0 {
        return;
    }
    let noise = source_mode.round() >= 1.0;
    let evo = evolution + time_s * 12.0;
    let s = map_scale.clamp(0.1, 10.0) * 0.02;
    let wm = wrap.round().clamp(0.0, 2.0) as i32;
    let src = buf.px.clone();
    let snap = FloatBuf {
        w: buf.w,
        h: buf.h,
        px: src.clone(),
        pad: buf.pad,
    };
    let padf = buf.pad as f32;
    let (w, h) = (buf.cw() as f32, buf.ch() as f32);
    // ponytail: single noise octave for the map, finer detail is what max_h/v are for
    let map_at = |x: f32, y: f32, ch: f32| -> f32 {
        if noise {
            super::stock::vnoise(x * s + evo * 0.13, y * s, evo * 0.031 + ch * 7.0)
        } else {
            let sx = (x.clamp(0.0, w - 1.0).round() as u32 + buf.pad) as usize;
            let sy = (y.clamp(0.0, h - 1.0).round() as u32 + buf.pad) as usize;
            displace_channel(&src[sy * buf.w as usize + sx], ch)
        }
    };
    let wrap_coord = |v: f32, m: f32| -> f32 {
        match wm {
            1 => ((v % m) + m) % m,
            2 => {
                let q = ((v % (2.0 * m)) + 2.0 * m) % (2.0 * m);
                if q > m {
                    2.0 * m - q
                } else {
                    q
                }
            }
            _ => v,
        }
    };
    for y in 0..buf.h {
        for x in 0..buf.w {
            let idx = (y * buf.w + x) as usize;
            if src[idx].a <= 0.0 {
                continue;
            }
            let cx = x as f32 - padf;
            let cy = y as f32 - padf;
            let mh = map_at(cx, cy, channel_h);
            let mv = map_at(cx, cy, channel_v);
            let ox = (mh - 0.5) * max_horizontal;
            let oy = (mv - 0.5) * max_vertical;
            let sx = wrap_coord(cx - ox, w) + padf;
            let sy = wrap_coord(cy - oy, h) + padf;
            buf.px[idx] = if wm == 0 {
                snap.sample(sx, sy)
            } else {
                snap.sample_wrapped(sx, sy)
            };
        }
    }
}

/// Unsharp-mask sharpen in place: `out = orig + amount * (orig - blurred)`.
/// `amount` is 0..200 (% of the high-frequency detail added back),
/// `radius` the blur sigma in buffer px (capped by `blur_buffer`).
pub fn apply_sharpen(buf: &mut FloatBuf, amount: f32, radius: f32) {
    use super::buffer::blur_buffer;
    let k = (amount / 100.0).clamp(0.0, 2.0);
    if k <= 0.01 {
        return;
    }
    let mut blurred = FloatBuf {
        w: buf.w,
        h: buf.h,
        px: buf.px.clone(),
        pad: buf.pad,
    };
    blur_buffer(&mut blurred, radius.max(0.5));
    for (dst, avg) in buf.px.iter_mut().zip(blurred.px.iter()) {
        if dst.a <= 0.0 {
            continue;
        }
        // Work on straight (un-premultiplied) color so dark fringes stay clean.
        let ia = 1.0 / dst.a.max(1e-6);
        let ib = 1.0 / avg.a.max(1e-6);
        let sharpen = |x: f32, y: f32| (x + (x - y) * k).clamp(0.0, 1.0) * dst.a;
        dst.r = sharpen(dst.r * ia, avg.r * ib);
        dst.g = sharpen(dst.g * ia, avg.g * ib);
        dst.b = sharpen(dst.b * ia, avg.b * ib);
    }
}

/// Edge vignette in place: darkens toward the frame corners.
/// `amount` 0..100 scales the falloff, `softness` 0..100 widens the
/// transition band (100 = feathered to the center).
pub fn apply_vignette(buf: &mut FloatBuf, amount: f32, softness: f32) {
    let k = (amount / 100.0).clamp(0.0, 1.0);
    if k <= 0.001 || buf.w == 0 || buf.h == 0 {
        return;
    }
    let soft = (softness / 100.0).clamp(0.0, 1.0);
    // Inner radius shrinks as softness grows: hard edge vs long feather.
    let inner = 0.5 * (1.0 - soft * 0.85);
    let outer = 0.5 + 0.28 * (1.0 - soft * 0.4);
    let span = (outer - inner).max(1e-3);
    for y in 0..buf.h {
        for x in 0..buf.w {
            let idx = (y * buf.w + x) as usize;
            if buf.px[idx].a <= 0.0 {
                continue;
            }
            let nx = (x as f32 + 0.5) / buf.w as f32 * 2.0 - 1.0;
            let ny = (y as f32 + 0.5) / buf.h as f32 * 2.0 - 1.0;
            // Elliptical distance so wide frames fall off evenly.
            let d = (nx * nx + ny * ny).sqrt() / std::f32::consts::SQRT_2;
            let t = ((d - inner) / span).clamp(0.0, 1.0);
            // Smoothstep the band to avoid ringing.
            let s = t * t * (3.0 - 2.0 * t);
            let m = 1.0 - k * s;
            let p = &mut buf.px[idx];
            p.r *= m;
            p.g *= m;
            p.b *= m;
        }
    }
}

/// Cel shading in place: luminance tone bands plus inked Sobel edges.
/// `levels` 2..8 posterizes luminance into that many bands (anchored at
/// 30% so shadows stay readable); `edge` 0..100 scales the ink.
pub fn apply_cel_shade(
    buf: &mut FloatBuf,
    levels: f32,
    edge: f32,
    highlight_intensity: f32,
    shadow_intensity: f32,
    highlight_tint: (Color, f32),
    shadow_tint: (Color, f32),
) {
    let n = levels.round().clamp(2.0, 8.0);
    let ek = (edge / 100.0).clamp(0.0, 1.0);
    // Highlight gain (default 1.0) and shadow floor (default 0.3) reduce
    // to the legacy `0.3 + 0.7 * band` at defaults, bit for bit.
    let gain = (highlight_intensity / 100.0).clamp(0.0, 2.0);
    let floor_v = 0.3 * (shadow_intensity / 100.0).clamp(0.0, 1.0);
    let (hi_col, hi_amt) = (highlight_tint.0, (highlight_tint.1 / 100.0).clamp(0.0, 1.0));
    let (sh_col, sh_amt) = (shadow_tint.0, (shadow_tint.1 / 100.0).clamp(0.0, 1.0));
    if buf.w == 0 || buf.h == 0 {
        return;
    }
    let src = buf.px.clone();
    let snap = FloatBuf {
        w: buf.w,
        h: buf.h,
        px: src,
        pad: buf.pad,
    };
    for y in 0..buf.h {
        for x in 0..buf.w {
            let idx = (y * buf.w + x) as usize;
            let p = snap.px[idx];
            if p.a <= 0.0 {
                continue;
            }
            let c = p.to_color();
            let lum = 0.299 * c.r + 0.587 * c.g + 0.114 * c.b;
            let band = ((lum * (n - 1.0)).round() / (n - 1.0)).clamp(0.0, 1.0);
            let shade = floor_v + (gain - floor_v) * band;
            let (mut r, mut g, mut b) = (c.r * shade, c.g * shade, c.b * shade);
            // Shadow tint weights dark bands, highlight tint bright bands.
            let sw = sh_amt * (1.0 - band);
            r += (sh_col.r - r) * sw;
            g += (sh_col.g - g) * sw;
            b += (sh_col.b - b) * sw;
            let hw = hi_amt * band;
            r += (hi_col.r - r) * hw;
            g += (hi_col.g - g) * hw;
            b += (hi_col.b - b) * hw;
            let e = super::stock::sobel(&snap, x, y);
            let ink = 1.0 - (e * ek * 2.0).clamp(0.0, 1.0);
            let out = Color::rgba(
                (r * ink).clamp(0.0, 1.0),
                (g * ink).clamp(0.0, 1.0),
                (b * ink).clamp(0.0, 1.0),
                c.a,
            );
            buf.px[idx] = Px::from_color(out);
        }
    }
}

/// Master tone curve in place: 256-entry LUT from the control points
/// (empty = identity, no-op). Straight-space RGB remap, alpha untouched.
pub fn apply_tone_curve(buf: &mut FloatBuf, curve: &[project::ProfilePoint]) {
    if buf.w == 0 || buf.h == 0 {
        return;
    }
    let mut lut = [0.0f32; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        *slot = project::sample_tone_curve(curve, i as f32 / 255.0);
    }
    // Identity fast path (avoids touching pixels at all).
    if lut
        .iter()
        .enumerate()
        .all(|(i, v)| (*v - i as f32 / 255.0).abs() < 1e-6)
    {
        return;
    }
    for p in buf.px.iter_mut() {
        if p.a <= 0.0 {
            continue;
        }
        let c = p.to_color();
        let at = |x: f32| lut[(x.clamp(0.0, 1.0) * 255.0).round() as usize];
        let out = Color::rgba(at(c.r), at(c.g), at(c.b), c.a);
        *p = Px::from_color(out);
    }
}

/// Oil painting in place: classic Kuwahara smoothing — each pixel takes
/// the mean of the lowest-variance quadrant in a `(radius+1)^2` window.
/// `radius` 1..4 bounds the cost (81 taps max); `amount` 0..100 blends
/// with the original.
pub fn apply_oil_paint(buf: &mut FloatBuf, radius: f32, amount: f32) {
    let r = radius.round().clamp(1.0, 4.0) as i32;
    let k = (amount / 100.0).clamp(0.0, 1.0);
    if k <= 0.0 || buf.w == 0 || buf.h == 0 {
        return;
    }
    let src = buf.px.clone();
    let snap = FloatBuf {
        w: buf.w,
        h: buf.h,
        px: src,
        pad: buf.pad,
    };
    let straight = |x: i32, y: i32| -> (f32, f32, f32) {
        if x < 0 || y < 0 || x >= snap.w as i32 || y >= snap.h as i32 {
            return (0.0, 0.0, 0.0);
        }
        let c = snap.px[(y as u32 * snap.w + x as u32) as usize].to_color();
        (c.r, c.g, c.b)
    };
    for y in 0..buf.h {
        for x in 0..buf.w {
            let idx = (y * buf.w + x) as usize;
            let p = snap.px[idx];
            if p.a <= 0.0 {
                continue;
            }
            let base = p.to_color();
            let mut best = (base.r, base.g, base.b);
            let mut best_v = f32::INFINITY;
            // Four overlapping quadrants around the pixel.
            for q in 0..4 {
                let (mut mr, mut mg, mut mb) = (0.0f32, 0.0f32, 0.0f32);
                let (mut sr, mut sg, mut sb) = (0.0f32, 0.0f32, 0.0f32);
                let mut n = 0.0f32;
                for j in -r..=0 {
                    for i in -r..=0 {
                        let (ox, oy) = match q {
                            0 => (i, j),
                            1 => (-i, j),
                            2 => (-i, -j),
                            _ => (i, -j),
                        };
                        let (cr, cg, cb) = straight(x as i32 + ox, y as i32 + oy);
                        mr += cr;
                        mg += cg;
                        mb += cb;
                        sr += cr * cr;
                        sg += cg * cg;
                        sb += cb * cb;
                        n += 1.0;
                    }
                }
                mr /= n;
                mg /= n;
                mb /= n;
                let vr = (sr / n - mr * mr).abs();
                let vg = (sg / n - mg * mg).abs();
                let vb = (sb / n - mb * mb).abs();
                let v = vr + vg + vb;
                if v < best_v {
                    best_v = v;
                    best = (mr, mg, mb);
                }
            }
            let out = Color::rgba(
                base.r + (best.0 - base.r) * k,
                base.g + (best.1 - base.g) * k,
                base.b + (best.2 - base.b) * k,
                base.a,
            );
            buf.px[idx] = Px::from_color(out);
        }
    }
}

/// 3-way match sampling: per-zone average RGB of a buffer, zones split
/// by luma thirds with the same smooth weights the grade kernel uses.
/// Stride-samples to a ≤48px grid so full-res image decodes stay cheap;
/// transparent pixels are skipped, empty zones fall back to the global
/// average (stable, never NaN).
#[derive(Debug, Clone, Copy, Default)]
pub struct ZoneAvgs {
    pub shadow: [f32; 3],
    pub mid: [f32; 3],
    pub high: [f32; 3],
}

fn match_luma(r: f32, g: f32, b: f32) -> f32 {
    0.299 * r + 0.587 * g + 0.114 * b
}

/// WGSL `smoothstep` twin (edge0 < edge1 only): the GPU kernel must
/// agree with this bit for bit within parity tolerance.
fn match_smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Zone weights for a luma value (shadow / mid / high sum to ≤ 1).
fn zone_weights(l: f32) -> (f32, f32, f32) {
    let s = 1.0 - match_smoothstep(0.25, 0.45, l);
    let h = match_smoothstep(0.55, 0.75, l);
    let m = (1.0 - s - h).max(0.0);
    (s, m, h)
}

pub fn zone_avgs(buf: &FloatBuf) -> ZoneAvgs {
    if buf.w == 0 || buf.h == 0 || buf.px.is_empty() {
        return ZoneAvgs::default();
    }
    let step = ((buf.w.max(buf.h) as f32 / 48.0).ceil() as u32).max(1);
    let mut acc = [[0.0f64; 3]; 3];
    let mut cnt = [0u32; 3];
    let mut gacc = [0.0f64; 3];
    let mut gcnt = 0u32;
    let mut y = 0;
    while y < buf.h {
        let mut x = 0;
        while x < buf.w {
            let p = buf.px[(y * buf.w + x) as usize];
            if p.a > 0.01 {
                let (s, m, h) = zone_weights(match_luma(p.r, p.g, p.b));
                let ws = [s, m, h];
                for (i, w) in ws.iter().enumerate() {
                    if *w > 0.001 {
                        acc[i][0] += (p.r * w) as f64;
                        acc[i][1] += (p.g * w) as f64;
                        acc[i][2] += (p.b * w) as f64;
                        // Weighted counts keep small zones honest.
                        cnt[i] += 1;
                    }
                }
                gacc[0] += p.r as f64;
                gacc[1] += p.g as f64;
                gacc[2] += p.b as f64;
                gcnt += 1;
            }
            x += step;
        }
        y += step;
    }
    let global = if gcnt > 0 {
        [
            gacc[0] / gcnt as f64,
            gacc[1] / gcnt as f64,
            gacc[2] / gcnt as f64,
        ]
    } else {
        [0.0, 0.0, 0.0]
    };
    let zone = |i: usize| {
        if cnt[i] > 0 {
            [
                (acc[i][0] / cnt[i] as f64) as f32,
                (acc[i][1] / cnt[i] as f64) as f32,
                (acc[i][2] / cnt[i] as f64) as f32,
            ]
        } else {
            [global[0] as f32, global[1] as f32, global[2] as f32]
        }
    };
    ZoneAvgs {
        shadow: zone(0),
        mid: zone(1),
        high: zone(2),
    }
}

/// 3-way grade in place: shift each pixel's zones from `src` averages
/// toward `refz` averages by `amount` 0..100. `luma_only` keeps hue
/// (Match Light); otherwise full RGB moves (Match Color).
pub fn apply_match_grade(
    buf: &mut FloatBuf,
    refz: &ZoneAvgs,
    src: &ZoneAvgs,
    amount: f32,
    luma_only: bool,
) {
    let k = (amount / 100.0).clamp(0.0, 1.0);
    if k <= 0.0 || buf.w == 0 || buf.h == 0 {
        return;
    }
    let dz = [
        [
            refz.shadow[0] - src.shadow[0],
            refz.shadow[1] - src.shadow[1],
            refz.shadow[2] - src.shadow[2],
        ],
        [
            refz.mid[0] - src.mid[0],
            refz.mid[1] - src.mid[1],
            refz.mid[2] - src.mid[2],
        ],
        [
            refz.high[0] - src.high[0],
            refz.high[1] - src.high[1],
            refz.high[2] - src.high[2],
        ],
    ];
    for p in buf.px.iter_mut() {
        if p.a <= 0.0 {
            continue;
        }
        let l = match_luma(p.r, p.g, p.b);
        let (ws, wm, wh) = zone_weights(l);
        if luma_only {
            let dl = ws * match_luma(dz[0][0], dz[0][1], dz[0][2])
                + wm * match_luma(dz[1][0], dz[1][1], dz[1][2])
                + wh * match_luma(dz[2][0], dz[2][1], dz[2][2]);
            let d = dl * k;
            p.r = (p.r + d).clamp(0.0, 1.0);
            p.g = (p.g + d).clamp(0.0, 1.0);
            p.b = (p.b + d).clamp(0.0, 1.0);
        } else {
            let dr = (ws * dz[0][0] + wm * dz[1][0] + wh * dz[2][0]) * k;
            let dg = (ws * dz[0][1] + wm * dz[1][1] + wh * dz[2][1]) * k;
            let db = (ws * dz[0][2] + wm * dz[1][2] + wh * dz[2][2]) * k;
            p.r = (p.r + dr).clamp(0.0, 1.0);
            p.g = (p.g + dg).clamp(0.0, 1.0);
            p.b = (p.b + db).clamp(0.0, 1.0);
        }
    }
}

/// Fill Match Color/Light zone averages on a cloned effect list:
/// reference content (raw, no ref effects/masks — so no cycles and no
/// ordering constraints) plus the layer's own content as the source.
/// Missing/empty references grade to identity. Returns `None` when no
/// match effect needs filling (callers keep the borrowed original).
pub fn resolve_match_stats(
    layer: &compositor::EvaluatedLayer,
    effects: &[compositor::EvaluatedEffect],
    stack: &compositor::EvaluatedStack,
    assets: &HashMap<String, Arc<RgbaImage>>,
) -> Option<Vec<compositor::EvaluatedEffect>> {
    use compositor::EvaluatedEffectType as E;
    let needs = effects.iter().any(|e| {
        e.enabled
            && matches!(
                &e.effect_type,
                E::MatchColor { reference_layer, .. } | E::MatchLight { reference_layer, .. }
                if !reference_layer.is_empty()
            )
    });
    if !needs {
        return None;
    }
    let sample = |l: &compositor::EvaluatedLayer| {
        super::layer::raster_layer_content(l, 64.0, 64.0, assets)
            .map(|b| zone_avgs(&b))
            .unwrap_or_default()
    };
    let src_zones = sample(layer);
    let mut out = effects.to_vec();
    for eff in out.iter_mut() {
        let ref_id = match &eff.effect_type {
            E::MatchColor {
                reference_layer, ..
            }
            | E::MatchLight {
                reference_layer, ..
            } => {
                if reference_layer.is_empty() {
                    continue;
                }
                reference_layer.clone()
            }
            _ => continue,
        };
        let rz = stack.get_layer(&ref_id).map(&sample).unwrap_or_default();
        let fill = |dst: &mut project::Color, z: [f32; 3]| {
            *dst = Color::rgba(z[0], z[1], z[2], 1.0);
        };
        match &mut eff.effect_type {
            E::MatchColor {
                ref_shadow,
                ref_mid,
                ref_high,
                src_shadow,
                src_mid,
                src_high,
                ..
            }
            | E::MatchLight {
                ref_shadow,
                ref_mid,
                ref_high,
                src_shadow,
                src_mid,
                src_high,
                ..
            } => {
                fill(ref_shadow, rz.shadow);
                fill(ref_mid, rz.mid);
                fill(ref_high, rz.high);
                fill(src_shadow, src_zones.shadow);
                fill(src_mid, src_zones.mid);
                fill(src_high, src_zones.high);
            }
            _ => {}
        }
    }
    Some(out)
}

/// 5x5 tent-blur of the alpha holes at `(x, y)` with radius `r`
/// (offsets ±r, ±r/2, weights 1-2-4-2-1, sum 144). Outside the pixmap
/// reads as hole: full-bleed layers get a contour. Shared by inner
/// glow (falloff) and rim light (band placement); the WGSL twins
/// unroll the same taps.
fn tent_holes(snap: &[Px], w: u32, h: u32, x: u32, y: u32, r: f32) -> f32 {
    tent_holes_at(snap, w, h, x as f32, y as f32, r)
}

/// Same tent blur centred at a fractional point (inner shadow offsets it).
fn tent_holes_at(snap: &[Px], w: u32, h: u32, cx: f32, cy: f32, r: f32) -> f32 {
    let hole = |sx: i32, sy: i32| -> f32 {
        if sx < 0 || sy < 0 || sx >= w as i32 || sy >= h as i32 {
            return 1.0;
        }
        1.0 - snap[(sy as u32 * w + sx as u32) as usize].a
    };
    let mut acc = 0.0f32;
    for i in -2i32..=2 {
        let wi = if i == 0 {
            4.0
        } else if i.abs() == 1 {
            2.0
        } else {
            1.0
        };
        for j in -2i32..=2 {
            let wj = if j == 0 {
                4.0
            } else if j.abs() == 1 {
                2.0
            } else {
                1.0
            };
            let sx = (cx + j as f32 * r * 0.5 + 0.5).floor() as i32;
            let sy = (cy + i as f32 * r * 0.5 + 0.5).floor() as i32;
            acc += wi * wj * hole(sx, sy);
        }
    }
    acc / 144.0
}

/// Combine source with a glow color under `g` (0..1 envelope) using
/// the card's blend mode. Twins mirror this branch for branch.
fn glow_combine(c: Color, glow: Color, g: f32, blend: project::GlowBlend) -> Color {
    use project::GlowBlend as B;
    let g = g.clamp(0.0, 1.0);
    let (br, bg, bb) = match blend {
        B::Normal => (glow.r, glow.g, glow.b),
        B::Screen => (
            1.0 - (1.0 - c.r) * (1.0 - glow.r),
            1.0 - (1.0 - c.g) * (1.0 - glow.g),
            1.0 - (1.0 - c.b) * (1.0 - glow.b),
        ),
        B::Add => (
            (c.r + glow.r).min(1.0),
            (c.g + glow.g).min(1.0),
            (c.b + glow.b).min(1.0),
        ),
        B::Multiply => (c.r * glow.r, c.g * glow.g, c.b * glow.b),
    };
    Color::rgba(
        c.r + (br - c.r) * g,
        c.g + (bg - c.g) * g,
        c.b + (bb - c.b) * g,
        c.a,
    )
}

/// Inner glow in place: light spilling inward from the alpha contour.
/// `size` 0..100 maps to a tent radius up to a quarter of the smaller
/// buffer side (resolution-independent); `intensity` scales the envelope.
pub fn apply_inner_glow(
    buf: &mut FloatBuf,
    size: f32,
    intensity: f32,
    color: Color,
    blend: project::GlowBlend,
) {
    let k = (intensity / 100.0).clamp(0.0, 1.0);
    if k <= 0.0 || buf.w == 0 || buf.h == 0 {
        return;
    }
    let r = size.clamp(0.0, 100.0) / 100.0 * buf.w.min(buf.h) as f32 * 0.25;
    let src = buf.px.clone();
    for y in 0..buf.h {
        for x in 0..buf.w {
            let idx = (y * buf.w + x) as usize;
            let p = src[idx];
            if p.a <= 0.0 {
                continue;
            }
            let g = tent_holes(&src, buf.w, buf.h, x, y, r) * k;
            buf.px[idx] = Px::from_color(glow_combine(p.to_color(), color, g, blend));
        }
    }
}

/// Inner shadow in place: the shifted alpha-hole envelope darkens the
/// inside of the contour. `size` maps to a tent radius, `distance` to the
/// shift (both fractions of the smaller buffer side, resolution independent),
/// `angle` is the shadow direction in degrees, and `smoothness` blends the
/// linear tent envelope toward a smoothstep falloff.
#[allow(clippy::too_many_arguments)]
pub fn apply_inner_shadow(
    buf: &mut FloatBuf,
    distance: f32,
    angle: f32,
    size: f32,
    smoothness: f32,
    intensity: f32,
    color: Color,
    blend: project::GlowBlend,
) {
    let k = (intensity / 100.0).clamp(0.0, 1.0);
    if k <= 0.0 || buf.w == 0 || buf.h == 0 {
        return;
    }
    let min_side = buf.w.min(buf.h) as f32;
    let shift = distance.clamp(0.0, 100.0) / 100.0 * min_side * 0.25;
    let rad = angle.to_radians();
    let (dx, dy) = (shift * rad.cos(), shift * rad.sin());
    let r = size.clamp(0.0, 100.0) / 100.0 * min_side * 0.25;
    let smooth = (smoothness / 100.0).clamp(0.0, 1.0);
    let src = buf.px.clone();
    for y in 0..buf.h {
        for x in 0..buf.w {
            let idx = (y * buf.w + x) as usize;
            let p = src[idx];
            if p.a <= 0.0 {
                continue;
            }
            let g0 = tent_holes_at(&src, buf.w, buf.h, x as f32 - dx, y as f32 - dy, r) * k;
            let eased = g0 * g0 * (3.0 - 2.0 * g0);
            let g = g0 + (eased - g0) * smooth;
            buf.px[idx] = Px::from_color(glow_combine(p.to_color(), color, g, blend));
        }
    }
}

/// 4x4 Bayer matrix (0..15) shared by the CPU kernel and the WGSL twin.
const BAYER_4X4: [[f32; 4]; 4] = [
    [0.0, 8.0, 2.0, 10.0],
    [12.0, 4.0, 14.0, 6.0],
    [3.0, 11.0, 1.0, 9.0],
    [15.0, 7.0, 13.0, 5.0],
];

/// Ordered dither in place: posterize each channel to `levels`
/// (2..32) with a Bayer threshold, blended by `amount`. Deterministic
/// (no time seed) so CPU/GPU/export agree exactly.
pub fn apply_dither(buf: &mut FloatBuf, amount: f32, levels: f32) {
    let k = (amount / 100.0).clamp(0.0, 1.0);
    let n = levels.round().clamp(2.0, 32.0);
    if k <= 0.0 || buf.w == 0 || buf.h == 0 {
        return;
    }
    for y in 0..buf.h {
        for x in 0..buf.w {
            let idx = (y * buf.w + x) as usize;
            let p = buf.px[idx];
            if p.a <= 0.0 {
                continue;
            }
            let t = (BAYER_4X4[(y & 3) as usize][(x & 3) as usize] + 0.5) / 16.0;
            let q = |c: f32| {
                let v = c * (n - 1.0);
                let i = v.floor();
                let step = if v - i > t { 1.0 } else { 0.0 };
                ((i + step) / (n - 1.0)).clamp(0.0, 1.0)
            };
            let c = p.to_color();
            let out = Color::rgba(
                c.r + (q(c.r) - c.r) * k,
                c.g + (q(c.g) - c.g) * k,
                c.b + (q(c.b) - c.b) * k,
                c.a,
            );
            buf.px[idx] = Px::from_color(out);
        }
    }
}

/// Sobel gradient of the alpha channel (outside the pixmap reads as
/// transparent, so full-bleed layers still get a contour edge).
fn sobel_alpha_grad(snap: &[Px], w: u32, h: u32, x: u32, y: u32) -> (f32, f32) {
    let a = |dx: i32, dy: i32| -> f32 {
        let sx = x as i32 + dx;
        let sy = y as i32 + dy;
        if sx < 0 || sy < 0 || sx >= w as i32 || sy >= h as i32 {
            return 0.0;
        }
        snap[(sy as u32 * w + sx as u32) as usize].a
    };
    let gx = -a(-1, -1) - 2.0 * a(-1, 0) - a(-1, 1) + a(1, -1) + 2.0 * a(1, 0) + a(1, 1);
    let gy = -a(-1, -1) - 2.0 * a(0, -1) - a(1, -1) + a(-1, 1) + 2.0 * a(0, 1) + a(1, 1);
    (gx, gy)
}

/// Stylized rim light in place: a soft band straddling the alpha
/// contour. `width` 0..100 grows the band (tent radius up to 32px);
/// `direction` (degrees, screen space) keys `Directional` mode to one
/// side; `Full` glows all around.
pub fn apply_rim_light(
    buf: &mut FloatBuf,
    directional: bool,
    direction: f32,
    width: f32,
    color: Color,
    intensity: f32,
    blend: project::GlowBlend,
) {
    let k = (intensity / 100.0).clamp(0.0, 1.0);
    if k <= 0.0 || buf.w == 0 || buf.h == 0 {
        return;
    }
    let r = width.clamp(0.0, 100.0) / 100.0 * 32.0;
    let rad = direction.to_radians();
    let (lx, ly) = (rad.cos(), rad.sin());
    let src = buf.px.clone();
    for y in 0..buf.h {
        for x in 0..buf.w {
            let idx = (y * buf.w + x) as usize;
            let p = src[idx];
            if p.a <= 0.0 {
                continue;
            }
            let g = tent_holes(&src, buf.w, buf.h, x, y, r);
            // Band peaks at the contour (g ≈ 0.3) and widens with r.
            let band = match_smoothstep(0.03, 0.3, g) * (1.0 - match_smoothstep(0.3, 0.6, g));
            if band <= 0.001 {
                continue;
            }
            // Facing factor from the contour outward normal (negated
            // alpha gradient, screen-space y-down).
            let (gx, gy) = sobel_alpha_grad(&src, buf.w, buf.h, x, y);
            let mag = (gx * gx + gy * gy).sqrt();
            let side = if directional && mag > 1e-5 {
                ((gx / mag) * -lx + (gy / mag) * -ly).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let c = p.to_color();
            buf.px[idx] = Px::from_color(glow_combine(c, color, band * side * k, blend));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use compositor::evaluation::EvaluatedEffectType;

    /// Opaque box with a transparent right half: shared fixture for the
    /// contour effects (inner glow + rim need a hard alpha edge).
    fn alpha_edge_buf() -> FloatBuf {
        let mut buf = FloatBuf {
            w: 32,
            h: 32,
            pad: 0,
            px: vec![
                Px {
                    r: 0.4,
                    g: 0.4,
                    b: 0.4,
                    a: 1.0
                };
                1024
            ],
        };
        for y in 0..32 {
            for x in 16..32 {
                buf.px[(y * 32 + x) as usize] = Px {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                };
            }
        }
        buf
    }

    #[test]
    fn inner_glow_lights_the_contour_not_the_fill() {
        use project::Color;
        // Wide fixture: the 14px tent radius must not reach the pixmap
        // border from the interior probe.
        let mut buf = FloatBuf {
            w: 64,
            h: 64,
            pad: 0,
            px: vec![
                Px {
                    r: 0.4,
                    g: 0.4,
                    b: 0.4,
                    a: 1.0
                };
                4096
            ],
        };
        for y in 0..64 {
            for x in 48..64 {
                buf.px[(y * 64 + x) as usize] = Px {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                };
            }
        }
        apply_inner_glow(
            &mut buf,
            60.0,
            100.0,
            Color::WHITE,
            project::GlowBlend::Normal,
        );
        // Just inside the edge (x=47): holes blur in → visible glow.
        let edge = buf.px[32 * 64 + 47];
        // Deep interior (x=32): holes blur out → near-original.
        let inner = buf.px[32 * 64 + 32];
        // Transparent side untouched.
        let out = buf.px[32 * 64 + 52];
        assert!(edge.r > 0.5, "edge must glow toward white, got {}", edge.r);
        assert!(
            inner.r < 0.45,
            "deep fill must stay near 0.4, got {}",
            inner.r
        );
        assert_eq!(out.a, 0.0);
    }

    fn inner_shadow_fixture() -> FloatBuf {
        let mut buf = FloatBuf {
            w: 64,
            h: 64,
            pad: 0,
            px: vec![
                Px {
                    r: 0.8,
                    g: 0.8,
                    b: 0.8,
                    a: 1.0
                };
                4096
            ],
        };
        for y in 0..64 {
            for x in 48..64 {
                buf.px[(y * 64 + x) as usize] = Px {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                };
            }
        }
        buf
    }

    #[test]
    fn inner_shadow_shades_inside_the_contour_with_smoothness_and_blend() {
        use project::{Color, GlowBlend};
        let base = inner_shadow_fixture();
        let mut sharp = base.clone();
        apply_inner_shadow(
            &mut sharp,
            40.0,
            0.0,
            30.0,
            0.0,
            100.0,
            Color::BLACK,
            GlowBlend::Normal,
        );
        // Shadow band hugs the left inner edge for angle 0.
        let edge = sharp.px[32 * 64 + 1];
        let interior = sharp.px[32 * 64 + 30];
        let outside = sharp.px[32 * 64 + 52];
        assert!(edge.r < 0.3, "left edge must darken, got {}", edge.r);
        assert!(
            (interior.r - 0.8).abs() < 0.02,
            "deep interior must stay near base 0.8, got {}",
            interior.r
        );
        assert_eq!(outside.a, 0.0, "transparent pixels stay untouched");

        let mut smooth = base.clone();
        apply_inner_shadow(
            &mut smooth,
            40.0,
            0.0,
            30.0,
            100.0,
            100.0,
            Color::BLACK,
            GlowBlend::Normal,
        );
        let max_diff = sharp
            .px
            .iter()
            .zip(smooth.px.iter())
            .map(|(a, b)| (a.r - b.r).abs())
            .fold(0.0f32, f32::max);
        assert!(
            max_diff > 0.05,
            "smoothness must reshape the falloff: {max_diff}"
        );

        let tint = Color::rgba(1.0, 0.2, 0.2, 1.0);
        let mut normal = base.clone();
        apply_inner_shadow(
            &mut normal,
            20.0,
            0.0,
            30.0,
            0.0,
            100.0,
            tint,
            GlowBlend::Normal,
        );
        let mut multiply = base.clone();
        apply_inner_shadow(
            &mut multiply,
            20.0,
            0.0,
            30.0,
            0.0,
            100.0,
            tint,
            GlowBlend::Multiply,
        );
        let blend_diff = normal
            .px
            .iter()
            .zip(multiply.px.iter())
            .map(|(a, b)| (a.r - b.r).abs().max((a.g - b.g).abs()))
            .fold(0.0f32, f32::max);
        assert!(
            blend_diff > 0.05,
            "blend mode must change the shadow color: {blend_diff}"
        );
    }

    #[test]
    fn dither_posterizes_to_levels_at_full_amount() {
        let mut buf = FloatBuf {
            w: 16,
            h: 16,
            pad: 0,
            px: vec![
                Px {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0
                };
                256
            ],
        };
        for y in 0..16 {
            for x in 0..16 {
                let v = (x as f32 + y as f32) / 30.0;
                buf.px[(y * 16 + x) as usize] = Px {
                    r: v,
                    g: v,
                    b: v,
                    a: 1.0,
                };
            }
        }
        apply_dither(&mut buf, 100.0, 2.0);
        // 2 levels: every channel snaps to exactly 0 or 1.
        for p in &buf.px {
            for v in [p.r, p.g, p.b] {
                assert!(v == 0.0 || v == 1.0, "must posterize, got {v}");
            }
        }
        // Zero amount is a no-op.
        let mut buf2 = alpha_edge_buf();
        let before = buf2.px.clone();
        apply_dither(&mut buf2, 0.0, 2.0);
        assert!(buf2.px.iter().zip(before.iter()).all(|(a, b)| a.r == b.r));
    }

    #[test]
    fn rim_light_directional_and_full_differ() {
        use project::Color;
        let mut dir = alpha_edge_buf();
        apply_rim_light(
            &mut dir,
            true,
            0.0,
            60.0,
            Color::WHITE,
            100.0,
            project::GlowBlend::Normal,
        );
        let mut full = alpha_edge_buf();
        apply_rim_light(
            &mut full,
            false,
            0.0,
            60.0,
            Color::WHITE,
            100.0,
            project::GlowBlend::Normal,
        );
        let d = dir.px[16 * 32 + 15].r;
        let f = full.px[16 * 32 + 15].r;
        assert!(f > 0.6, "full rim must light the contour, got {f}");
        // Direction 0° (light from +x = the transparent side): the
        // contour normal points +x there, so directional ≈ full here…
        assert!(d > 0.6, "facing contour must light, got {d}");
        // …but flipping the light to 180° must kill it.
        let mut back = alpha_edge_buf();
        apply_rim_light(
            &mut back,
            true,
            180.0,
            60.0,
            Color::WHITE,
            100.0,
            project::GlowBlend::Normal,
        );
        let b = back.px[16 * 32 + 15].r;
        assert!(b < d - 0.2, "backlit contour must stay dark: {b} vs {d}");
    }
    #[test]
    fn cel_shade_bands_luminance_and_inks_edges() {
        use project::Color;
        // Mid-gray bands to a flat tone; a hard black/white edge inks dark.
        let mut buf = FloatBuf {
            w: 8,
            h: 2,
            pad: 0,
            px: vec![
                Px {
                    r: 0.5,
                    g: 0.5,
                    b: 0.5,
                    a: 1.0
                };
                16
            ],
        };
        for x in 0..4 {
            buf.px[x as usize] = Px {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            };
            buf.px[(8 + x) as usize] = Px {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            };
        }
        apply_cel_shade(
            &mut buf,
            4.0,
            60.0,
            100.0,
            100.0,
            (Color::WHITE, 0.0),
            (Color::BLACK, 0.0),
        );
        // Flat gray region (x=6,7 clear of the blocks): banded to one
        // tone, no ink (no edges).
        let g0 = buf.px[6 + 8].to_color();
        let g1 = buf.px[7 + 8].to_color();
        assert!(
            (g0.r - g1.r).abs() < 1e-5,
            "flat area must band flat: {g0:?} vs {g1:?}"
        );
        // The black/white boundary pixel inks darker than either neighbor.
        let edge = buf.px[3].to_color();
        assert!(edge.r < 0.4, "edge must ink, got {edge:?}");
    }

    #[test]
    fn cel_shade_tints_and_intensities() {
        use project::Color;
        // Uniform dark gray: shadow tint at full amount recolors shadows.
        let mut buf = FloatBuf {
            w: 4,
            h: 1,
            pad: 0,
            px: vec![
                Px {
                    r: 0.1,
                    g: 0.1,
                    b: 0.1,
                    a: 1.0
                };
                4
            ],
        };
        apply_cel_shade(
            &mut buf,
            4.0,
            0.0,
            100.0,
            100.0,
            (Color::WHITE, 0.0),
            (Color::rgb(1.0, 0.0, 0.0), 100.0),
        );
        let s = buf.px[1].to_color();
        assert!(s.r > 0.9 && s.g < 0.1, "shadow must tint red, got {s:?}");
        // Uniform bright gray: highlight tint at full amount recolors.
        let mut buf = FloatBuf {
            w: 4,
            h: 1,
            pad: 0,
            px: vec![
                Px {
                    r: 0.9,
                    g: 0.9,
                    b: 0.9,
                    a: 1.0
                };
                4
            ],
        };
        apply_cel_shade(
            &mut buf,
            4.0,
            0.0,
            100.0,
            100.0,
            (Color::rgb(0.0, 0.0, 1.0), 100.0),
            (Color::BLACK, 0.0),
        );
        let s = buf.px[1].to_color();
        assert!(
            s.b > 0.9 && s.r < 0.1,
            "highlight must tint blue, got {s:?}"
        );
        // Shadow intensity 0 lifts the floor: same dark gray renders at band.
        let mut buf = FloatBuf {
            w: 4,
            h: 1,
            pad: 0,
            px: vec![
                Px {
                    r: 0.5,
                    g: 0.5,
                    b: 0.5,
                    a: 1.0
                };
                4
            ],
        };
        apply_cel_shade(
            &mut buf,
            4.0,
            0.0,
            100.0,
            0.0,
            (Color::WHITE, 0.0),
            (Color::BLACK, 0.0),
        );
        let s = buf.px[1].to_color();
        // band = round(0.5*3)/3 = 2/3, shade = 0 + 1*2/3 -> 0.5*2/3.
        assert!(
            (s.r - 1.0 / 3.0).abs() < 1e-4,
            "floor 0 must lift to band, got {s:?}"
        );
    }

    #[test]
    fn tone_curve_empty_is_identity() {
        let mut buf = FloatBuf {
            w: 8,
            h: 2,
            pad: 0,
            px: (0..16)
                .map(|i| Px {
                    r: i as f32 / 15.0,
                    g: 0.5,
                    b: 0.25,
                    a: 1.0,
                })
                .collect(),
        };
        let before = buf.px.clone();
        apply_tone_curve(&mut buf, &[]);
        for (a, b) in before.iter().zip(buf.px.iter()) {
            assert!(
                (a.r - b.r).abs() < 1e-6 && (a.g - b.g).abs() < 1e-6 && (a.b - b.b).abs() < 1e-6
            );
        }
    }

    #[test]
    fn tone_curve_s_shape_lifts_shadows_crushes_highlights() {
        use project::ProfilePoint;
        // Gentle S: (0,0) (0.25,0.35) (0.75,0.65) (1,1).
        let curve = vec![
            ProfilePoint::new(0.0, 0.0),
            ProfilePoint::new(0.25, 0.35),
            ProfilePoint::new(0.75, 0.65),
            ProfilePoint::new(1.0, 1.0),
        ];
        let mut buf = FloatBuf {
            w: 4,
            h: 1,
            pad: 0,
            px: vec![
                Px {
                    r: 0.1,
                    g: 0.1,
                    b: 0.1,
                    a: 1.0,
                },
                Px {
                    r: 0.5,
                    g: 0.5,
                    b: 0.5,
                    a: 1.0,
                },
                Px {
                    r: 0.9,
                    g: 0.9,
                    b: 0.9,
                    a: 1.0,
                },
                Px {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.0,
                },
            ],
        };
        apply_tone_curve(&mut buf, &curve);
        let (dark, mid, bright, empty) = (
            buf.px[0].to_color(),
            buf.px[1].to_color(),
            buf.px[2].to_color(),
            buf.px[3],
        );
        assert!(dark.r > 0.1, "shadows lift, got {dark:?}");
        assert!((mid.r - 0.5).abs() < 0.05, "mid holds, got {mid:?}");
        assert!(bright.r < 0.9, "highlights crush, got {bright:?}");
        assert_eq!(empty.a, 0.0, "transparent pixels untouched");
    }

    #[test]
    fn oil_paint_smooths_noise_keeps_flat() {
        // Flat color is a fixed point at any radius.
        let mut buf = FloatBuf {
            w: 8,
            h: 8,
            pad: 0,
            px: vec![
                Px {
                    r: 0.2,
                    g: 0.4,
                    b: 0.6,
                    a: 1.0
                };
                64
            ],
        };
        apply_oil_paint(&mut buf, 3.0, 100.0);
        for p in &buf.px {
            let c = p.to_color();
            assert!(
                (c.r - 0.2).abs() < 1e-5 && (c.g - 0.4).abs() < 1e-5 && (c.b - 0.6).abs() < 1e-5
            );
        }
        // Amount 0 is identity even on noise.
        let mut noisy = FloatBuf {
            w: 8,
            h: 8,
            pad: 0,
            px: (0..64)
                .map(|i| Px {
                    r: (i as f32 % 7.0) / 7.0,
                    g: 0.5,
                    b: 0.5,
                    a: 1.0,
                })
                .collect(),
        };
        let before = noisy.px.clone();
        apply_oil_paint(&mut noisy, 2.0, 0.0);
        for (a, b) in noisy.px.iter().zip(before.iter()) {
            assert!(
                (a.r - b.r).abs() < 1e-6
                    && (a.g - b.g).abs() < 1e-6
                    && (a.b - b.b).abs() < 1e-6
                    && (a.a - b.a).abs() < 1e-6
            );
        }
    }

    #[test]
    fn test_tiler_grid_mirror_and_shapes() {
        let mut buf = FloatBuf {
            w: 100,
            h: 100,
            pad: 0,
            px: vec![
                Px {
                    r: 1.0,
                    g: 0.5,
                    b: 0.25,
                    a: 1.0
                };
                100 * 100
            ],
        };
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 100.0,
            res_h: 100.0,
            duration_s: 10.0,
            playing: false,
        };

        // Mode: Grid, Shape: Circle, Mirror: true, Random: 50%
        let eff = EvaluatedEffectType::Tiler {
            tiles_x: 2.0,
            tiles_y: 2.0,
            mode: project::TileMode::Grid,
            mirror: true,
            offset_x: 0.0,
            offset_y: 0.0,
            cell: project::TileCell::Circle,
            seed: 12.0,
            amount: 50.0,
        };
        apply_effect_pixels(&mut buf, 100.0, 100.0, &eff, &ctx);

        // Outside circular aperture should be transparent
        // Top-left pixel (0,0) is outside the circle of the top-left tile
        assert_eq!(buf.px[0].a, 0.0);
        // Center of top-left tile (25, 25) is inside
        assert!(buf.px[25 * 100 + 25].a > 0.0);
    }

    #[test]
    fn test_tiler_radial_and_hex_modes() {
        for mode in [
            project::TileMode::Radial,
            project::TileMode::Hex,
            project::TileMode::Triangle,
        ] {
            let mut buf = FloatBuf {
                w: 60,
                h: 60,
                pad: 0,
                px: vec![
                    Px {
                        r: 0.8,
                        g: 0.2,
                        b: 0.4,
                        a: 1.0
                    };
                    60 * 60
                ],
            };
            let ctx = RasterFx {
                time_s: 0.0,
                frame: 0,
                res_w: 60.0,
                res_h: 60.0,
                duration_s: 10.0,
                playing: false,
            };
            let eff = EvaluatedEffectType::Tiler {
                tiles_x: 3.0,
                tiles_y: 3.0,
                mode,
                mirror: false,
                offset_x: 0.1,
                offset_y: 0.1,
                cell: project::TileCell::Square,
                seed: 42.0,
                amount: 30.0,
            };
            apply_effect_pixels(&mut buf, 60.0, 60.0, &eff, &ctx);
            // Verify buffer has pixels with ink
            let ink_count = buf.px.iter().filter(|p| p.a > 0.5).count();
            assert!(ink_count > 0, "mode {mode:?} should render ink");
        }
    }

    fn warp_test_ctx() -> RasterFx {
        RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 100.0,
            res_h: 100.0,
            duration_s: 10.0,
            playing: false,
        }
    }

    fn warp_gradient_buf() -> FloatBuf {
        let mut buf = FloatBuf::clear(100, 100);
        for y in 0..100 {
            for x in 0..100 {
                buf.px[(y * 100 + x) as usize] = Px {
                    r: x as f32 / 100.0,
                    g: 0.2,
                    b: 0.4,
                    a: 1.0,
                };
            }
        }
        buf
    }

    #[test]
    fn test_warp_identity_pins_are_noop() {
        let mut buf = warp_gradient_buf();
        let before = buf.px.clone();
        let eff = EvaluatedEffectType::Warp {
            amount: 0.0,
            scale: 1.0,
            cols: 4.0,
            rows: 4.0,
            pins: Vec::new(),
        };
        apply_effect_pixels(&mut buf, 100.0, 100.0, &eff, &warp_test_ctx());
        assert!(
            buf.px
                .iter()
                .zip(before.iter())
                .all(|(a, b)| a.r == b.r && a.g == b.g && a.b == b.b && a.a == b.a),
            "empty pins + zero amount must not touch pixels"
        );
    }

    #[test]
    fn test_warp_pin_drags_pixels() {
        let ctx = warp_test_ctx();
        let mut plain = warp_gradient_buf();
        let plain_fx = EvaluatedEffectType::Warp {
            amount: 0.0,
            scale: 1.0,
            cols: 4.0,
            rows: 4.0,
            pins: Vec::new(),
        };
        apply_effect_pixels(&mut plain, 100.0, 100.0, &plain_fx, &ctx);

        // Bottom-right pin pushed +40x: output(x) samples src(x-40).
        let mut pins = vec![project::WarpPin::default(); project::WARP_PIN_COUNT];
        pins[project::warp::pin_index(3, 3, 4, 4)] = project::WarpPin::new(40.0, 0.0);
        let mut buf = warp_gradient_buf();
        let eff = EvaluatedEffectType::Warp {
            amount: 0.0,
            scale: 1.0,
            cols: 4.0,
            rows: 4.0,
            pins,
        };
        apply_effect_pixels(&mut buf, 100.0, 100.0, &eff, &ctx);

        let diff = buf
            .px
            .iter()
            .zip(plain.px.iter())
            .filter(|(a, b)| (a.r - b.r).abs() > 1e-3)
            .count();
        assert!(diff > 100, "pin must visibly displace pixels, got {diff}");
        // Bilinear resample keeps nearly all ink (edges go transparent).
        let ink: f32 = buf.px.iter().map(|p| p.a).sum();
        assert!(ink > 0.9 * 100.0 * 100.0, "ink preserved: {ink}");
    }

    fn puppet_fx(pins: Vec<project::PuppetDeform>) -> EvaluatedEffectType {
        EvaluatedEffectType::Puppet {
            expansion: 0.0,
            stiffness: 2.0,
            pins,
        }
    }

    #[test]
    fn test_puppet_identity_pins_are_noop() {
        let mut buf = warp_gradient_buf();
        let before = buf.px.clone();
        let eff = puppet_fx(Vec::new());
        apply_effect_pixels(&mut buf, 100.0, 100.0, &eff, &warp_test_ctx());
        assert!(
            buf.px
                .iter()
                .zip(before.iter())
                .all(|(a, b)| a.r == b.r && a.g == b.g && a.b == b.b && a.a == b.a),
            "empty pins must not touch pixels"
        );
    }

    #[test]
    fn test_puppet_pin_drags_pixels() {
        let ctx = warp_test_ctx();
        let mut plain = warp_gradient_buf();
        apply_effect_pixels(&mut plain, 100.0, 100.0, &puppet_fx(Vec::new()), &ctx);

        // Center pin pushed +10x inside an expansion radius: nearby
        // output(x) samples src(x-10); far pixels stay put.
        let mut buf = warp_gradient_buf();
        let eff = EvaluatedEffectType::Puppet {
            expansion: 50.0,
            stiffness: 2.0,
            pins: vec![project::PuppetDeform {
                x: 50.0,
                y: 50.0,
                dx: 10.0,
                dy: 0.0,
            }],
        };
        apply_effect_pixels(&mut buf, 100.0, 100.0, &eff, &ctx);

        let diff = buf
            .px
            .iter()
            .zip(plain.px.iter())
            .filter(|(a, b)| (a.r - b.r).abs() > 1e-3)
            .count();
        assert!(diff > 100, "pin must visibly displace pixels, got {diff}");
        let ink: f32 = buf.px.iter().map(|p| p.a).sum();
        assert!(ink > 0.9 * 100.0 * 100.0, "ink preserved: {ink}");
    }

    #[test]
    fn displacement_full_modes_and_gradient_geometry() {
        use project::{FillGradient, GradientType};
        let ctx = warp_test_ctx();
        // Noise map actually moves pixels on a gradient card.
        let mut card = warp_gradient_buf();
        let before = card.px.clone();
        apply_displacement_full(
            &mut card,
            DisplacementArgs {
                max_horizontal: 40.0,
                max_vertical: 40.0,
                source_mode: 1.0,
                channel_h: 4.0,
                channel_v: 4.0,
                map_scale: 2.0,
                wrap: 0.0,
                evolution: 30.0,
                time_s: 1.0,
            },
        );
        let moved = card
            .px
            .iter()
            .zip(before.iter())
            .filter(|(a, b)| (a.r - b.r).abs() > 0.02)
            .count();
        assert!(moved > 200, "noise map must move pixels, got {moved}");
        for p in &card.px {
            for v in [p.r, p.g, p.b, p.a] {
                assert!(
                    v.is_finite() && (0.0..=1.0).contains(&v),
                    "out of range {v}"
                );
            }
        }
        // Repeat wrap on self-map stays finite too.
        let mut card2 = warp_gradient_buf();
        apply_displacement_full(
            &mut card2,
            DisplacementArgs {
                max_horizontal: 60.0,
                max_vertical: 60.0,
                source_mode: 0.0,
                channel_h: 0.0,
                channel_v: 1.0,
                map_scale: 1.0,
                wrap: 1.0,
                evolution: 0.0,
                time_s: 0.0,
            },
        );
        assert!(card2
            .px
            .iter()
            .all(|p| [p.r, p.g, p.b, p.a].iter().all(|v| v.is_finite())));
        // Radial gradient honors an off-center focus: the focus pixel
        // must sample stop 0 (black) while the far corner goes white.
        let mut buf = FloatBuf {
            w: 32,
            h: 32,
            pad: 0,
            px: vec![
                Px {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0
                };
                1024
            ],
        };
        let eff = EvaluatedEffectType::GradientRamp {
            gradient: FillGradient {
                stops: vec![
                    project::GradientStop::new(0.0, project::Color::BLACK),
                    project::GradientStop::new(1.0, project::Color::WHITE),
                ],
                angle: 0.0,
                gradient_type: GradientType::Radial,
            },
            center_x: 25.0,
            center_y: 25.0,
            radius: 71.0,
            dither: 0.0,
            fill_alpha: false,
        };
        apply_effect_pixels(&mut buf, 32.0, 32.0, &eff, &ctx);
        assert!(buf.px[8 * 32 + 8].r < 0.15, "focus must be near stop 0");
        assert!(
            buf.px[31 * 32 + 31].r > 0.85,
            "far corner must reach stop 1"
        );
    }

    #[test]
    fn contour_effects_fire_on_full_bleed_content() {
        use project::Color;
        // Fully opaque mid-gray: no alpha edge anywhere inside, so the
        // pixmap border itself must read as the contour.
        let mut glow = FloatBuf {
            w: 32,
            h: 32,
            pad: 0,
            px: vec![
                Px {
                    r: 0.4,
                    g: 0.4,
                    b: 0.4,
                    a: 1.0
                };
                1024
            ],
        };
        apply_inner_glow(
            &mut glow,
            60.0,
            100.0,
            Color::WHITE,
            project::GlowBlend::Normal,
        );
        let border = glow.px[16 * 32].r;
        let center = glow.px[16 * 32 + 16].r;
        assert!(
            border > center + 0.05,
            "full-bleed border must glow inward: {border} vs {center}"
        );
        let mut rim = FloatBuf {
            w: 32,
            h: 32,
            pad: 0,
            px: vec![
                Px {
                    r: 0.4,
                    g: 0.4,
                    b: 0.4,
                    a: 1.0
                };
                1024
            ],
        };
        apply_rim_light(
            &mut rim,
            false,
            0.0,
            60.0,
            Color::WHITE,
            100.0,
            project::GlowBlend::Normal,
        );
        let rborder = rim.px[16 * 32].r;
        let rcenter = rim.px[16 * 32 + 16].r;
        assert!(
            rborder > rcenter + 0.05,
            "full-bleed border must rim: {rborder} vs {rcenter}"
        );
    }

    #[test]
    fn rim_width_widens_the_lit_band() {
        use project::Color;
        let lit = |width: f32| {
            let mut buf = alpha_edge_buf();
            apply_rim_light(
                &mut buf,
                false,
                0.0,
                width,
                Color::WHITE,
                100.0,
                project::GlowBlend::Normal,
            );
            buf.px.iter().filter(|p| p.r > 0.55).count()
        };
        let narrow = lit(15.0);
        let wide = lit(85.0);
        assert!(
            wide > narrow + 20,
            "width must widen the band: {narrow} vs {wide}"
        );
    }

    #[test]
    fn glow_blend_modes_differ() {
        use project::{Color, GlowBlend};
        let base = Color::rgb(0.2, 0.2, 0.2);
        let glow = Color::rgb(0.6, 0.4, 0.2);
        let r = |b: GlowBlend| glow_combine(base, glow, 1.0, b).r;
        let (n, s, a, m) = (
            r(GlowBlend::Normal),
            r(GlowBlend::Screen),
            r(GlowBlend::Add),
            r(GlowBlend::Multiply),
        );
        assert!((n - 0.6).abs() < 1e-5, "normal mixes to glow: {n}");
        assert!((s - 0.68).abs() < 1e-5, "screen lifts: {s}");
        assert!((a - 0.8).abs() < 1e-5, "add sums: {a}");
        assert!((m - 0.12).abs() < 1e-5, "multiply darkens: {m}");
        // And the kernel actually routes the card's blend choice.
        let mut buf = FloatBuf {
            w: 16,
            h: 16,
            pad: 0,
            px: vec![
                Px {
                    r: 0.2,
                    g: 0.2,
                    b: 0.2,
                    a: 1.0
                };
                256
            ],
        };
        for y in 0..16 {
            for x in 8..16 {
                buf.px[(y * 16 + x) as usize] = Px {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                };
            }
        }
        let mut scr = buf.clone();
        apply_inner_glow(&mut scr, 100.0, 100.0, glow, GlowBlend::Screen);
        let mut mul = buf;
        apply_inner_glow(&mut mul, 100.0, 100.0, glow, GlowBlend::Multiply);
        let edge = |b: &FloatBuf| b.px[8 * 16 + 7].r;
        assert!(
            (edge(&scr) - edge(&mul)).abs() > 0.05,
            "kernel must honor blend"
        );
    }

    #[test]
    fn gradient_fill_alpha_writes_or_clips() {
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 16.0,
            res_h: 16.0,
            duration_s: 0.0,
            playing: false,
        };
        // Stops carry alpha 0.5 so fill_alpha is actually observable.
        let grad = project::FillGradient {
            stops: vec![
                project::GradientStop::new(0.0, project::Color::rgba(0.0, 0.0, 1.0, 0.5)),
                project::GradientStop::new(1.0, project::Color::rgba(1.0, 0.0, 0.0, 0.5)),
            ],
            angle: 0.0,
            gradient_type: project::GradientType::Linear,
        };
        // Fill on: the ramp writes its own (stop) alpha across the canvas.
        let mut buf = FloatBuf::clear(16, 16);
        let eff = EvaluatedEffectType::GradientRamp {
            gradient: grad.clone(),
            center_x: 50.0,
            center_y: 50.0,
            radius: 71.0,
            dither: 0.0,
            fill_alpha: true,
        };
        apply_effect_pixels(&mut buf, 16.0, 16.0, &eff, &ctx);
        assert!(
            (buf.px[0].a - 0.5).abs() < 1e-6,
            "ramp alpha written: {}",
            buf.px[0].a
        );
        // Fill off (default): dest alpha excluded from the fill.
        let mut buf = FloatBuf::clear(16, 16);
        let eff = EvaluatedEffectType::GradientRamp {
            gradient: grad,
            center_x: 50.0,
            center_y: 50.0,
            radius: 71.0,
            dither: 0.0,
            fill_alpha: false,
        };
        apply_effect_pixels(&mut buf, 16.0, 16.0, &eff, &ctx);
        assert_eq!(buf.px[0].a, 0.0);
    }
}
