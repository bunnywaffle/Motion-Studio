use super::affine::{fold_transform_proj, skew_about, Proj};
use super::buffer::{blur_buffer, FloatBuf};
use super::effects::RasterFx;
use super::layer::{
    apply_adjustment, apply_bloom, apply_layer_fx, blit_projective, layer_base_dims,
    layer_comp_map, layer_effect_padding, layer_local_box, layer_render_box, projected_bbox,
    raster_layer_content,
};
use super::mask::apply_masks;
use super::pixel::Px;
use compositor::EvaluatedEffectType;
use image::RgbaImage;
use project::{BlendMode, Color, LayerSource};
use renderer::GpuCompositeLayer;
use std::collections::HashMap;
use std::sync::Arc;

/// One accumulated GPU-composite layer: straight RGBA8 pixels plus the
/// forward work->output map (CPU replay fallback) and its inverse in
/// UV space for the shader.
struct GpuSegmentLayer {
    bytes: Vec<u8>,
    w: u32,
    h: u32,
    map: Proj,
    uv: [[f32; 4]; 3],
    opacity: f32,
    blend: BlendMode,
}

const IDENTITY_UV: [[f32; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// dst-UV -> src-UV columns for the GPU shader from the forward
/// work-px -> output-px projective map (third row = perspective divide).
/// None when the map is singular.
fn dst_to_src_uv(map: &Proj, ww: f32, wh: f32, ow: f32, oh: f32) -> Option<[[f32; 4]; 3]> {
    let inv = map.inverse()?;
    let m = inv.m;
    Some([
        [m[0][0] * ow / ww, m[1][0] * ow / wh, m[2][0] * ow, 0.0],
        [m[0][1] * oh / wh, m[1][1] * oh / wh, m[2][1] * oh, 0.0],
        [m[0][2] / ww, m[1][2] / wh, m[2][2], 0.0],
    ])
}

/// Push under-layers replicating the CPU aura stages (Outer Glow then
/// Drop Shadow, drawn under the content) into the GPU segment. Buffers
/// are built in work-buffer space with the layer opacity baked into
/// their alpha; the shadow layer's map is translated in output px.
fn push_aura_gpu_layers(
    segment: &mut Vec<GpuSegmentLayer>,
    layer: &compositor::EvaluatedLayer,
    work: &FloatBuf,
    map: Proj,
    k: f32,
    ow: f32,
    oh: f32,
) {
    let op = layer.effective_opacity.clamp(0.0, 1.0);
    let ww = work.w.max(1) as f32;
    let wh = work.h.max(1) as f32;
    // Outer glow: blurred, spread-boosted silhouette tinted by color.
    for eff in &layer.effects {
        if !eff.enabled {
            continue;
        }
        if let EvaluatedEffectType::OuterGlow {
            size,
            spread,
            opacity,
            color,
            ..
        } = &eff.effect_type
        {
            let glow_radius = (size * k).clamp(0.5, 2048.0);
            let glow_opacity = (opacity / 100.0).clamp(0.0, 1.0);
            if glow_opacity > 0.01 && glow_radius > 0.5 {
                let mut sil = FloatBuf::clear(work.w, work.h);
                for (d, s) in sil.px.iter_mut().zip(work.px.iter()) {
                    let a = if *spread > 5.0 {
                        (s.a * (1.0 + *spread / 20.0)).clamp(0.0, 1.0)
                    } else {
                        s.a
                    };
                    *d = Px {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a,
                    };
                }
                blur_buffer(&mut sil, glow_radius);
                let mut buf = FloatBuf::clear(work.w, work.h);
                for (d, s) in buf.px.iter_mut().zip(sil.px.iter()) {
                    let a = (s.a * glow_opacity * op).clamp(0.0, 1.0);
                    *d = Px {
                        r: color.r * a,
                        g: color.g * a,
                        b: color.b * a,
                        a,
                    };
                }
                if let Some(uv) = dst_to_src_uv(&map, ww, wh, ow, oh) {
                    segment.push(GpuSegmentLayer {
                        bytes: buf.to_rgba8(),
                        w: work.w,
                        h: work.h,
                        map,
                        uv,
                        opacity: 1.0,
                        blend: BlendMode::Normal,
                    });
                }
            }
            break;
        }
    }
    // Drop shadow: sharp silhouette tinted, offset in output px.
    for eff in &layer.effects {
        if !eff.enabled {
            continue;
        }
        if let EvaluatedEffectType::DropShadow {
            distance,
            angle,
            opacity,
            color,
            ..
        } = &eff.effect_type
        {
            let rad = angle.to_radians();
            let sh_alpha = (opacity / 100.0).clamp(0.0, 1.0) * 0.75;
            if sh_alpha * op > 0.01 {
                let mut buf = FloatBuf::clear(work.w, work.h);
                for (d, s) in buf.px.iter_mut().zip(work.px.iter()) {
                    let a = (s.a * sh_alpha * op).clamp(0.0, 1.0);
                    *d = Px {
                        r: color.r * a,
                        g: color.g * a,
                        b: color.b * a,
                        a,
                    };
                }
                let shifted =
                    Proj::translation(distance * rad.cos() * k, distance * rad.sin() * k).mul(map);
                if let Some(uv) = dst_to_src_uv(&shifted, ww, wh, ow, oh) {
                    segment.push(GpuSegmentLayer {
                        bytes: buf.to_rgba8(),
                        w: work.w,
                        h: work.h,
                        map: shifted,
                        uv,
                        opacity: 1.0,
                        blend: BlendMode::Normal,
                    });
                }
            }
            break;
        }
    }
}

/// Composite the accumulated segment over dst on the GPU; on any miss,
/// replay the segment through the CPU blit+blend path.
fn flush_gpu_segment(dst: &mut FloatBuf, segment: &mut Vec<GpuSegmentLayer>, ow: u32, oh: u32) {
    if segment.is_empty() {
        return;
    }
    let taken: Vec<GpuSegmentLayer> = std::mem::take(segment);
    let base = dst.to_rgba8();
    let mut layers: Vec<GpuCompositeLayer<'_>> = Vec::with_capacity(taken.len() + 1);
    layers.push(GpuCompositeLayer {
        pixels: &base,
        width: ow,
        height: oh,
        dst_to_src: IDENTITY_UV,
        opacity: 1.0,
        blend: BlendMode::Normal,
    });
    for l in &taken {
        layers.push(GpuCompositeLayer {
            pixels: &l.bytes,
            width: l.w,
            height: l.h,
            dst_to_src: l.uv,
            opacity: l.opacity,
            blend: l.blend,
        });
    }
    match crate::buffer::gpu_composite_rgba(ow, oh, [0.0, 0.0, 0.0, 0.0], &layers) {
        Some(rgba) => {
            *dst = crate::buffer::floatbuf_from_straight_rgba8(ow, oh, &rgba);
        }
        None => {
            // CPU replay (GPU vanished mid-comp): same separable blit +
            // single blend pass as the direct path, at u8 precision.
            for l in &taken {
                let work = crate::buffer::floatbuf_from_straight_rgba8(l.w, l.h, &l.bytes);
                let mut sub = FloatBuf::clear(ow, oh);
                blit_projective(
                    &mut sub,
                    &work,
                    l.map,
                    l.opacity,
                    BlendMode::Normal,
                    None,
                    None,
                );
                for (idx, s) in sub.px.iter().enumerate() {
                    if s.a <= 0.003 {
                        continue;
                    }
                    let x = (idx % ow as usize) as i32;
                    let y = (idx / ow as usize) as i32;
                    dst.px[idx].blend_over_at(*s, l.blend, x, y);
                }
            }
        }
    }
}

/// Full composition raster at `out_w` x `out_h` (canvas px).
pub struct RasterizeCompArgs<'a> {
    pub stack: &'a compositor::EvaluatedStack,
    pub comp_w: f32,
    pub comp_h: f32,
    pub bg: Color,
    pub out_w: u32,
    pub out_h: u32,
    pub time_s: f32,
    pub frame: i64,
    pub playing: bool,
    pub duration_s: f32,
    pub assets: &'a mut HashMap<String, Arc<RgbaImage>>,
}

pub fn rasterize_comp(args: RasterizeCompArgs<'_>) -> FloatBuf {
    let RasterizeCompArgs {
        stack,
        comp_w,
        comp_h,
        bg,
        out_w,
        out_h,
        time_s,
        frame,
        playing,
        duration_s,
        assets,
    } = args;
    let (ow, oh) = (out_w.max(1), out_h.max(1));
    let mut dst = FloatBuf::clear(ow, oh);
    // Background: opaque fills; anything else stays transparent. The
    // viewer paints its own checkerboard behind transparent comps —
    // export buffers must never bake one in (it would ship as gray
    // squares in movies and dirty PNG alpha).
    if bg.a >= 0.999 {
        let p = Px::from_color(bg);
        for px in dst.px.iter_mut() {
            *px = p;
        }
    } else if bg.a > 0.0 {
        let p = Px::from_color(bg);
        for px in dst.px.iter_mut() {
            let mut out = *px;
            out.over(p);
            *px = out;
        }
    }

    let fx = RasterFx {
        time_s,
        frame,
        res_w: comp_w,
        res_h: comp_h,
        duration_s,
        playing,
    };
    // Scale from composition px to output px.
    let k = ow as f32 / comp_w.max(1.0);
    // GPU segment accumulation: eligible layers collect here and flush
    // as one composite pass (adjustment/complex layers flush first).
    let gpu_ok = crate::buffer::gpu_accelerated();
    let mut gpu_segment: Vec<GpuSegmentLayer> = Vec::new();
    let camera = stack.camera;

    for layer in stack.render_layers_depth_sorted() {
        if !layer.is_rendered() {
            continue;
        }
        if matches!(
            &layer.source,
            LayerSource::Null { .. } | LayerSource::Audio { .. }
        ) {
            // Null control and audio layers carry no pixels — transform only.
            continue;
        }
        if matches!(&layer.source, LayerSource::Adjustment) {
            flush_gpu_segment(&mut dst, &mut gpu_segment, ow, oh);
            // True AE semantics: adjustment layers post-process everything
            // composited beneath them, respecting masks, opacity, and blend mode.
            let (base_w, base_h) = layer_base_dims(layer, comp_w, comp_h, assets);
            let pristine = dst.clone();
            let mut work = dst.clone();
            apply_adjustment(&mut work, &layer.effects, &fx);

            let mask_cov = if !layer.masks.is_empty() {
                let sx = ow as f32 / base_w.max(1.0);
                let sy = oh as f32 / base_h.max(1.0);
                let scale_xform =
                    compositor::AffineTransform2D::from_scale(project::Vec2::new(sx, sy));
                let scaled_masks: Vec<compositor::EvaluatedMask> = layer
                    .masks
                    .iter()
                    .map(|m| {
                        let mut sm = m.clone();
                        sm.transform.local_matrix = scale_xform * sm.transform.local_matrix;
                        sm.feather *= (sx + sy) * 0.5;
                        sm.expansion *= (sx + sy) * 0.5;
                        sm
                    })
                    .collect();
                crate::mask::evaluate_mask_coverage(ow, oh, &scaled_masks)
            } else {
                None
            };

            let eff_op = layer.effective_opacity.clamp(0.0, 1.0);
            for y in 0..oh {
                for x in 0..ow {
                    let idx = (y * ow + x) as usize;
                    let orig = pristine.px[idx];
                    let adj = work.px[idx];
                    let m = mask_cov.as_ref().map(|cov| cov[idx]).unwrap_or(1.0);
                    let alpha = (m * eff_op).clamp(0.0, 1.0);

                    if alpha <= 0.001 {
                        continue;
                    }

                    let target_px = if layer.blend_mode == BlendMode::Normal {
                        adj
                    } else {
                        let mut b = orig;
                        b.blend_over_at(adj, layer.blend_mode, x as i32, y as i32);
                        b
                    };

                    dst.px[idx] = Px {
                        r: orig.r + (target_px.r - orig.r) * alpha,
                        g: orig.g + (target_px.g - orig.g) * alpha,
                        b: orig.b + (target_px.b - orig.b) * alpha,
                        a: orig.a + (target_px.a - orig.a) * alpha,
                    };
                }
            }
            continue;
        }
        // Base dims mirror the viewer estimate (anchor/pivot consistent).
        // Pen/path shapes use their raster frame (arbitrary local coords).
        let (base_w, base_h) = layer_base_dims(layer, comp_w, comp_h, assets);
        let local_box = layer_local_box(layer, base_w, base_h);
        let render_box = layer_render_box(layer, base_w, base_h);
        let pad = layer_effect_padding(layer, base_w, base_h);
        let (frame_ox, frame_oy) = (local_box.min.x, local_box.min.y);
        let (eff_ox, eff_oy) = if pad > 0.0 {
            (frame_ox - pad, frame_oy - pad)
        } else {
            (frame_ox, frame_oy)
        };
        // Local->world affine from the evaluated matrix, scaled to output.
        // Content px (0, 0) is local `frame origin`, hence `W * origin`.
        let Some(comp_map) = layer_comp_map(layer, &camera) else {
            continue;
        };
        let mut map = Proj::translation(k * comp_w / 2.0, k * comp_h / 2.0)
            .mul(Proj::scale(k, k))
            .mul(comp_map)
            .mul(Proj::translation(eff_ox, eff_oy));
        // Perspective skew folds into the map (local skew about center).
        for eff in &layer.effects {
            if !eff.enabled {
                continue;
            }
            if let EvaluatedEffectType::Perspective { skew_x, skew_y } = &eff.effect_type {
                if skew_x.abs() >= 0.05 || skew_y.abs() >= 0.05 {
                    // Work-buffer coords: padding shifts content center.
                    map = map.mul(Proj::from_aff(skew_about(
                        *skew_x,
                        *skew_y,
                        base_w / 2.0 + pad,
                        base_h / 2.0 + pad,
                    )));
                }
                break;
            }
        }
        // Transform stock plug-in folds into the map (output-space).
        for eff in &layer.effects {
            if !eff.enabled {
                continue;
            }
            if let EvaluatedEffectType::Stock { plugin, params, .. } = &eff.effect_type {
                if *plugin == project::StockPlugin::TransformFx {
                    use compositor::fx::stock_p;
                    map = fold_transform_proj(
                        map,
                        ow as f32 * 0.5,
                        oh as f32 * 0.5,
                        stock_p(*plugin, params, 0) * k,
                        stock_p(*plugin, params, 1) * k,
                        stock_p(*plugin, params, 2),
                        stock_p(*plugin, params, 3),
                    );
                }
            }
        }
        // Output bounds: projected AABB of the local content box in output px.
        let Some(bbox) = projected_bbox(&comp_map, &render_box) else {
            continue;
        };
        let x0 = ((bbox.min.x + comp_w / 2.0) * k).floor().max(0.0) as u32;
        let y0 = ((bbox.min.y + comp_h / 2.0) * k).floor().max(0.0) as u32;
        let x1 = ((bbox.max.x + comp_w / 2.0) * k).ceil().min(ow as f32) as u32;
        let y1 = ((bbox.max.y + comp_h / 2.0) * k).ceil().min(oh as f32) as u32;
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        // Local content pixmap (comp px; images native).
        let content = raster_layer_content(layer, base_w, base_h, assets);
        let Some(content) = content else { continue };
        // Per-pixel local effects (checker/gradient/tiler/warp/noise/
        // shader/colors...).
        {
            let mut work = content;
            // Masks shape alpha before effects (AE order). Framed (path)
            // layers raster frame-relative, so mask paths shift by `-origin`.
            if frame_ox != 0.0 || frame_oy != 0.0 {
                use compositor::AffineTransform2D;
                use project::Vec2;
                let shift = AffineTransform2D::from_translation(Vec2::new(-frame_ox, -frame_oy));
                let shifted_masks: Vec<compositor::EvaluatedMask> = layer
                    .masks
                    .iter()
                    .map(|m| {
                        let mut m = m.clone();
                        let lm = m.transform.local_matrix;
                        m.transform.local_matrix = shift * lm;
                        m
                    })
                    .collect();
                apply_masks(&mut work, &shifted_masks);
            } else {
                apply_masks(&mut work, &layer.masks);
            }
            if pad > 0.0 {
                let pad_u = pad as u32;
                let mut padded = FloatBuf::clear(work.w + pad_u * 2, work.h + pad_u * 2);
                padded.pad = pad_u;
                for y in 0..work.h {
                    for x in 0..work.w {
                        padded.put(
                            (x + pad_u) as i32,
                            (y + pad_u) as i32,
                            work.get(x as i32, y as i32),
                        );
                    }
                }
                work = padded;
            }
            // Match Color/Light sample their reference here (stack +
            // assets available); filled zones ride the effects into both
            // the CPU chain and the GPU uniforms.
            let match_resolved =
                super::effects::resolve_match_stats(layer, &layer.effects, stack, assets);
            let fx_effects: &[compositor::EvaluatedEffect] = match match_resolved.as_ref() {
                Some(v) => v,
                None => &layer.effects,
            };
            // Stylized/color chains run on the parity-audited GPU pipeline
            // (same twins the viewport layer path uses); a mismatching
            // chain transparently falls back to the exact CPU treatment.
            // Aura flag per layer: Normal blends may serve Drop Shadow /
            // Outer Glow on the chain — comp blits the CPU aura itself
            // otherwise, so the flag must match the layer's blend mode.
            let aura_handled = apply_layer_fx(
                &mut work,
                base_w,
                base_h,
                fx_effects,
                &fx,
                true,
                layer.blend_mode == BlendMode::Normal,
            );
            // Blur + bloom radius (convolution on the content pixmap).
            let mut blur_total = 0.0f32;
            let mut bloom: Option<(f32, f32)> = None;
            for eff in &layer.effects {
                if !eff.enabled {
                    continue;
                }
                match &eff.effect_type {
                    EvaluatedEffectType::GaussianBlur { radius } => blur_total += *radius,
                    EvaluatedEffectType::Bloom { intensity, radius } if *intensity > 0.5 => {
                        bloom = Some((*intensity, *radius));
                    }
                    _ => {}
                }
            }
            if blur_total > 0.25 {
                blur_buffer(&mut work, blur_total * k.max(0.5));
            }
            if let Some((intensity, radius)) = bloom {
                if !crate::buffer::bloom_buffer(&mut work, intensity, radius * k.max(0.5)) {
                    apply_bloom(&mut work, intensity, radius * k.max(0.5));
                }
            }
            // GPU segment: layers ride the GPU compositor (content/fx
            // above already applied); aura stages the fx chain did not
            // bake become under-layers in the same segment.
            if gpu_ok {
                if let Some(uv) = dst_to_src_uv(
                    &map,
                    work.w.max(1) as f32,
                    work.h.max(1) as f32,
                    ow as f32,
                    oh as f32,
                ) {
                    if !aura_handled {
                        push_aura_gpu_layers(
                            &mut gpu_segment,
                            layer,
                            &work,
                            map,
                            k,
                            ow as f32,
                            oh as f32,
                        );
                    }
                    gpu_segment.push(GpuSegmentLayer {
                        bytes: work.to_rgba8(),
                        w: work.w,
                        h: work.h,
                        map,
                        uv,
                        opacity: layer.effective_opacity.clamp(0.0, 1.0),
                        blend: layer.blend_mode,
                    });
                    continue;
                }
            }
            flush_gpu_segment(&mut dst, &mut gpu_segment, ow, oh);
            // Drop shadow params (drawn under at blit). The GPU aura chain
            // may have baked it into `work` already — skip to avoid doubles
            // (same gating as the layer path).
            let mut shadow = None;
            if !aura_handled {
                for eff in &layer.effects {
                    if !eff.enabled {
                        continue;
                    }
                    if let EvaluatedEffectType::DropShadow {
                        distance,
                        angle,
                        opacity,
                        color,
                        ..
                    } = &eff.effect_type
                    {
                        let rad = angle.to_radians();
                        shadow = Some((
                            distance * rad.cos() * k,
                            distance * rad.sin() * k,
                            (opacity / 100.0).clamp(0.0, 1.0) * 0.75,
                            *color,
                        ));
                        break;
                    }
                }
            }
            // Outer glow blit (skipped when the GPU chain baked it).
            if !aura_handled {
                for eff in &layer.effects {
                    if !eff.enabled {
                        continue;
                    }
                    if let EvaluatedEffectType::OuterGlow {
                        size,
                        spread,
                        opacity,
                        color,
                        ..
                    } = &eff.effect_type
                    {
                        let glow_radius = (size * k).clamp(0.5, 2048.0);
                        let glow_opacity = (opacity / 100.0).clamp(0.0, 1.0);
                        if glow_opacity > 0.01 && glow_radius > 0.5 {
                            let mut sil = FloatBuf::clear(work.w, work.h);
                            let spread_val = *spread;
                            for (d, s) in sil.px.iter_mut().zip(work.px.iter()) {
                                let a = if spread_val > 5.0 {
                                    (s.a * (1.0 + spread_val / 20.0)).clamp(0.0, 1.0)
                                } else {
                                    s.a
                                };
                                *d = Px {
                                    r: 0.0,
                                    g: 0.0,
                                    b: 0.0,
                                    a,
                                };
                            }
                            crate::buffer::blur_buffer(&mut sil, glow_radius);
                            let mut glow_sub = FloatBuf::clear(x1 - x0, y1 - y0);
                            let glow_shifted =
                                Proj::translation(-(x0 as f32), -(y0 as f32)).mul(map);
                            crate::layer::blit_projective(
                                &mut glow_sub,
                                &work,
                                glow_shifted,
                                layer.effective_opacity.clamp(0.0, 1.0),
                                BlendMode::Normal,
                                Some((0.0, 0.0, glow_opacity, *color)),
                                Some(&sil),
                            );
                            for y in 0..glow_sub.h {
                                for x in 0..glow_sub.w {
                                    let gp = glow_sub.px[(y * glow_sub.w + x) as usize];
                                    if gp.a > 0.003 {
                                        let idx = ((y0 + y) * ow + (x0 + x)) as usize;
                                        dst.px[idx].blend_over(gp, BlendMode::Normal);
                                    }
                                }
                            }
                        }
                        break;
                    }
                }
            }
            // Blit sub-region.
            let mut sub = FloatBuf::clear(x1 - x0, y1 - y0);
            // NOTE: blit_affine walks dst pixels; map translates output px
            // to local px, so shift the map by the sub-region origin.
            let shifted = Proj::translation(-(x0 as f32), -(y0 as f32)).mul(map);
            // Shadow needs the content blurred for softness: reuse blur.
            // Blit isolated with Normal (transparent backdrop): exotic
            // blend math below runs ONCE against the live backdrop pixels.
            // Blending here too would apply the mode twice (once vs
            // transparent black, which zeroes multiplicative modes) and
            // corrupt every non-Normal layer (notably opaque shape fills).
            blit_projective(
                &mut sub,
                &work,
                shifted,
                layer.effective_opacity.clamp(0.0, 1.0),
                BlendMode::Normal,
                shadow,
                None,
            );
            // Composite sub-region back: single blend vs the live buffer
            // pixels below (exact per-pixel backdrop for every mode).
            for y in 0..sub.h {
                for x in 0..sub.w {
                    let s = sub.px[(y * sub.w + x) as usize];
                    if s.a <= 0.003 {
                        continue;
                    }
                    let dx = x0 + x;
                    let dy = y0 + y;
                    let mut d = dst.px[(dy * ow + dx) as usize];
                    d.blend_over_at(s, layer.blend_mode, dx as i32, dy as i32);
                    dst.px[(dy * ow + dx) as usize] = d;
                }
            }
        }
    }
    flush_gpu_segment(&mut dst, &mut gpu_segment, ow, oh);
    dst
}

#[cfg(test)]
mod tests {
    use super::*;
    use compositor::{LayerStackEvaluator, SceneGraph};
    use project::{Composition, Layer, TimeCode, Vec2};

    #[test]
    fn rasterize_comp_blends_match_expectations_on_either_path() {
        let mut comp = Composition::new("c", "C", 64, 48, 30.0, TimeCode::from_frames(150, 30.0));
        let mut red = Layer::solid(
            "r",
            "red",
            Color::rgb(1.0, 0.0, 0.0),
            64,
            48,
            TimeCode::zero(30.0),
            TimeCode::from_frames(150, 30.0),
        );
        red.transform.position.set_value(Vec2::ZERO);
        red.transform.anchor_point.set_value(Vec2::new(32.0, 24.0));
        let mut blue = Layer::solid(
            "b",
            "blue",
            Color::rgb(0.0, 0.0, 1.0),
            32,
            48,
            TimeCode::zero(30.0),
            TimeCode::from_frames(150, 30.0),
        );
        blue.transform.position.set_value(Vec2::new(16.0, 0.0));
        blue.transform.anchor_point.set_value(Vec2::new(16.0, 24.0));
        blue.blend_mode = BlendMode::Multiply;
        // Stack order is top-first (AE convention): blue on top of red.
        comp.add_layer(blue).unwrap();
        comp.add_layer(red).unwrap();
        let graph = SceneGraph::from_composition(&comp).expect("graph");
        let stack = LayerStackEvaluator::new().evaluate(&graph, &TimeCode::zero(30.0));
        let mut assets = HashMap::new();
        let out = rasterize_comp(RasterizeCompArgs {
            stack: &stack,
            comp_w: 64.0,
            comp_h: 48.0,
            bg: Color::BLACK,
            out_w: 64,
            out_h: 48,
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &mut assets,
        });
        let left = out.px[(24 * 64 + 2) as usize];
        assert!(left.r > 0.9 && left.a > 0.9, "left stays red: {left:?}");
        let right = out.px[(24 * 64 + 48) as usize];
        assert!(
            right.r < 0.08 && right.b < 0.08 && right.a > 0.9,
            "right multiply red*blue is black: {right:?}"
        );
    }
    #[test]
    fn rasterize_comp_shadow_lands_beside_layer_on_either_path() {
        let mut comp = Composition::new("c2", "C2", 64, 48, 30.0, TimeCode::from_frames(150, 30.0));
        let mut red = Layer::solid(
            "r",
            "red",
            Color::rgb(1.0, 0.0, 0.0),
            64,
            48,
            TimeCode::zero(30.0),
            TimeCode::from_frames(150, 30.0),
        );
        red.transform.position.set_value(Vec2::ZERO);
        red.transform.anchor_point.set_value(Vec2::new(32.0, 24.0));
        let mut blue = Layer::solid(
            "b",
            "blue",
            Color::rgb(0.0, 0.0, 1.0),
            16,
            48,
            TimeCode::zero(30.0),
            TimeCode::from_frames(150, 30.0),
        );
        blue.transform.position.set_value(Vec2::new(8.0, 0.0));
        blue.transform.anchor_point.set_value(Vec2::new(8.0, 24.0));
        blue.effects.push(project::Effect::drop_shadow(
            "sh",
            8.0,
            0.0,
            0.0,
            100.0,
            Color::BLACK,
        ));
        // Stack order is top-first: shadowed blue over the red base.
        comp.add_layer(blue).unwrap();
        comp.add_layer(red).unwrap();
        let graph = SceneGraph::from_composition(&comp).expect("graph");
        let stack = LayerStackEvaluator::new().evaluate(&graph, &TimeCode::zero(30.0));
        let mut assets = HashMap::new();
        let out = rasterize_comp(RasterizeCompArgs {
            stack: &stack,
            comp_w: 64.0,
            comp_h: 48.0,
            bg: Color::BLACK,
            out_w: 64,
            out_h: 48,
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &mut assets,
        });
        let inside = out.px[(24 * 64 + 44) as usize];
        assert!(inside.b > 0.9, "inside the blue layer: {inside:?}");
        let shaded = out.px[(24 * 64 + 52) as usize];
        assert!(
            shaded.r > 0.05 && shaded.r < 0.5 && shaded.b < 0.08,
            "east of the layer the shadow darkens red to ~0.25: {shaded:?}"
        );
    }

    fn raster_3d_layer(id: &str, color: Color, z: f32, rot_y: f32) -> project::Layer {
        let mut layer = project::Layer::solid(
            id,
            id,
            color,
            40,
            40,
            TimeCode::zero(30.0),
            TimeCode::from_frames(150, 30.0),
        );
        layer
            .transform
            .anchor_point
            .set_value(Vec2::new(20.0, 20.0));
        layer.transform.position_z.set_value(z);
        layer.transform.rotation_y.set_value(rot_y);
        layer
    }

    #[test]
    fn rasterize_comp_perspective_scales_and_depth_sorts() {
        let mut comp = Composition::new("c3", "C3", 64, 64, 30.0, TimeCode::from_frames(150, 30.0));
        // Far red (z=+600 halves size) is stacked above near blue (z=-600 doubles size); depth sorting must draw the near layer last.
        comp.add_layer(raster_3d_layer(
            "far",
            Color::rgb(1.0, 0.0, 0.0),
            600.0,
            0.0,
        ))
        .unwrap();
        comp.add_layer(raster_3d_layer(
            "near",
            Color::rgb(0.0, 0.0, 1.0),
            -600.0,
            0.0,
        ))
        .unwrap();
        let graph = SceneGraph::from_composition(&comp).expect("graph");
        let stack = LayerStackEvaluator::new().evaluate(&graph, &TimeCode::zero(30.0));
        let mut assets = HashMap::new();
        let out = rasterize_comp(RasterizeCompArgs {
            stack: &stack,
            comp_w: 64.0,
            comp_h: 64.0,
            bg: Color::BLACK,
            out_w: 64,
            out_h: 64,
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &mut assets,
        });
        let center = out.px[(32 * 64 + 32) as usize];
        assert!(
            center.b > 0.9 && center.r < 0.1,
            "near blue must cover far red: {center:?}"
        );
        let edge = out.px[(32 * 64 + 32 + 34) as usize];
        assert!(edge.b > 0.5, "near layer scaled 2x with depth: {edge:?}");
    }

    #[test]
    fn rasterize_comp_3d_tilt_foreshortens_layer() {
        let mut comp = Composition::new("c4", "C4", 64, 64, 30.0, TimeCode::from_frames(150, 30.0));
        comp.add_layer(raster_3d_layer(
            "tilt",
            Color::rgb(0.0, 1.0, 0.0),
            0.0,
            60.0,
        ))
        .unwrap();
        let graph = SceneGraph::from_composition(&comp).expect("graph");
        let stack = LayerStackEvaluator::new().evaluate(&graph, &TimeCode::zero(30.0));
        let mut assets = HashMap::new();
        let out = rasterize_comp(RasterizeCompArgs {
            stack: &stack,
            comp_w: 64.0,
            comp_h: 64.0,
            bg: Color::BLACK,
            out_w: 64,
            out_h: 64,
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &mut assets,
        });
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (64usize, 0usize, 64usize, 0usize);
        for y in 0..64 {
            for x in 0..64 {
                if out.px[y * 64 + x].g > 0.3 {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        let w = max_x - min_x + 1;
        let h = max_y - min_y + 1;
        assert!(w < 30, "rotY 60° should foreshorten width to ~20px: {w}");
        assert!(h > 30, "un-tilted height stays ~40px: {h}");
    }
}
