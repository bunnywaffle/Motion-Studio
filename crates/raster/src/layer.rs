use compositor::{
    AffineTransform2D, BoundingBox2D, EvaluatedEffect, EvaluatedEffectType, EvaluatedLayer,
};
use image::RgbaImage;
use project::{BlendMode, Color, LayerSource, ShapeType, StockPlugin, Vec2};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use super::affine::{aff_apply, aff_invert, aff_mul, fold_transform_proj, skew_about, Aff, Proj};
use super::buffer::{blur_buffer, FloatBuf};
use super::effects::{apply_effect_pixels, apply_sharpen, apply_vignette, RasterFx};
use super::mask::apply_masks;
use super::pixel::{gradient_axis, sample_fill_gradient, Px};
use super::shapes::{
    fill_ellipse, fill_ellipse_gradient, fill_path, fill_path_gradient, fill_rect,
    fill_rect_gradient, stroke_path, stroke_path_gradient, StrokeMask, StrokePathArgs,
    StrokePathGradientArgs, StrokePosition, StrokeStyle,
};
use super::stock::apply_stock;
use super::text::{raster_text, StrokePos, TextSpec};

// Layer + composition raster
// ---------------------------------------------------------------------------

/// Everything the rasterizer needs for one frame.
pub struct FrameCtx<'a> {
    pub comp_w: f32,
    pub comp_h: f32,
    pub fit: f32,
    pub time_s: f32,
    pub frame: i64,
    pub playing: bool,
    pub duration_s: f32,
    pub assets: &'a mut HashMap<String, Arc<RgbaImage>>,
}

/// Decoded image cache lookup (shared per panel), keyed by asset id.
pub fn decoded_asset(
    assets: &mut HashMap<String, Arc<RgbaImage>>,
    asset_id: &str,
    path: &std::path::Path,
) -> Option<Arc<RgbaImage>> {
    if let Some(hit) = assets.get(asset_id) {
        return Some(hit.clone());
    }
    // Decode at native resolution: layer anchors, bounds, and content
    // boxes are computed from the source dimensions, so a downscaled
    // preview decode would shift the image relative to its pivot.
    let img = image::open(path).ok()?.to_rgba8();
    let arc = Arc::new(img);
    assets.insert(asset_id.to_string(), arc.clone());
    Some(arc)
}

/// Rasterize one layer's content in LOCAL coords (unrotated, comp px).
/// Returns the content pixmap plus its local size. Adjustment layers and
/// empty content return None (adjustments post-process the composite).
pub fn raster_content(layer: &EvaluatedLayer, base_w: f32, base_h: f32) -> Option<FloatBuf> {
    // Instance-along-path replaces normal raster: the layer's own content
    // (minus instance effects, so no recursion) is stamped N times along
    // its resolved guide path. Works for shapes and text alike.
    if let Some(inst) = layer
        .effects
        .iter()
        .find(|e| e.enabled && matches!(e.effect_type, EvaluatedEffectType::InstancePath { .. }))
    {
        if let EvaluatedEffectType::InstancePath {
            count,
            spread,
            offset,
            follow,
            scale,
        } = &inst.effect_type
        {
            return raster_instanced(RasterInstancedArgs {
                layer,
                count: *count,
                spread: *spread,
                offset: *offset,
                follow: *follow,
                scale: *scale,
                base_w,
                base_h,
            });
        }
    }
    match &layer.source {
        LayerSource::Solid {
            color,
            fill_gradient,
            ..
        } => {
            let mut buf =
                FloatBuf::clear(base_w.ceil().max(1.0) as u32, base_h.ceil().max(1.0) as u32);
            match fill_gradient {
                Some(gradient) => {
                    let axis = gradient_axis(base_w, base_h, gradient.angle);
                    for y in 0..buf.h {
                        for x in 0..buf.w {
                            buf.px[(y * buf.w + x) as usize] =
                                Px::from_color(sample_fill_gradient(
                                    gradient,
                                    x as f32 + 0.5,
                                    y as f32 + 0.5,
                                    axis,
                                ));
                        }
                    }
                }
                None => {
                    let p = Px::from_color(color.value);
                    for px in buf.px.iter_mut() {
                        *px = p;
                    }
                }
            }
            Some(buf)
        }
        LayerSource::Shape { shape_type } => {
            let (w, h) = (base_w.max(2.0), base_h.max(2.0));
            let mut buf = FloatBuf::clear(w.ceil() as u32, h.ceil() as u32);
            match shape_type {
                ShapeType::Rectangle {
                    corner_radius,
                    fill,
                    fill_gradient,
                    stroke,
                    stroke_width,
                    stroke_position,
                    line_cap,
                    line_join,
                    dash,
                    dash_gap,
                    dash_offset,
                    width_profile,
                    ..
                } => {
                    // Corner radius is stored unscaled; content is unscaled.
                    // Strokes run over a rounded-rectangle path so corners
                    // match the fill exactly. An enabled Trim Path effect
                    // trims through the same path pipeline (trim windows
                    // never expand bounds, so the fixed box stays valid);
                    // without trim the fast SDF fills apply.
                    let style = StrokeStyle::from_shape(
                        line_cap,
                        line_join,
                        dash.value,
                        dash_gap.value,
                        dash_offset.value,
                    );
                    let pos = StrokePosition::from_str(stroke_position);
                    let nib = stroke_width.value.max(0.0);
                    let do_fill = fill.value.a > 0.0;
                    let do_stroke = nib > 0.0 && (stroke.value.a > 0.0 || fill.value.a > 0.0);
                    let sc = if stroke.value.a > 0.0 {
                        stroke.value
                    } else {
                        fill.value
                    };
                    // Outer strokes live outside the edge: the content box
                    // grows by the nib on every side (see layer_base_dims)
                    // and the shape draws shifted by the pad.
                    let pad = pos.pad(nib);
                    let (sw, sh) = ((w - 2.0 * pad).max(2.0), (h - 2.0 * pad).max(2.0));
                    let base =
                        project::Path::rounded_rectangle(pad, pad, sw, sh, corner_radius.value);
                    let use_path = pad > 0.0 || has_trim_path(&layer.effects);
                    let shaped_svg = if use_path {
                        apply_trim_only(&base, &layer.effects).to_svg()
                    } else {
                        base.to_svg()
                    };
                    let mask = match pos {
                        StrokePosition::Center => StrokeMask::None,
                        StrokePosition::Inner => {
                            if use_path {
                                StrokeMask::Path {
                                    svg: &shaped_svg,
                                    origin: Vec2::ZERO,
                                    inner: true,
                                }
                            } else {
                                StrokeMask::Rect {
                                    w,
                                    h,
                                    cr: corner_radius.value,
                                    inner: true,
                                }
                            }
                        }
                        StrokePosition::Outer => StrokeMask::Path {
                            svg: &shaped_svg,
                            origin: Vec2::ZERO,
                            inner: false,
                        },
                    };
                    match fill_gradient {
                        Some(gradient) => {
                            if do_fill {
                                if use_path {
                                    fill_path_gradient(
                                        &mut buf,
                                        &shaped_svg,
                                        gradient,
                                        Vec2::ZERO,
                                        (sw, sh),
                                    );
                                } else {
                                    fill_rect_gradient(
                                        &mut buf,
                                        w,
                                        h,
                                        corner_radius.value,
                                        gradient,
                                    );
                                }
                            }
                            if do_stroke {
                                stroke_path_gradient(
                                    &mut buf,
                                    StrokePathGradientArgs {
                                        path_data: &shaped_svg,
                                        nib,
                                        gradient,
                                        origin: Vec2::ZERO,
                                        frame_size: (sw, sh),
                                        style,
                                        mask,
                                        profile: width_profile,
                                    },
                                );
                            }
                        }
                        None => {
                            if do_fill {
                                if use_path {
                                    fill_path(
                                        &mut buf,
                                        &shaped_svg,
                                        Px::from_color(fill.value),
                                        Vec2::ZERO,
                                    );
                                } else {
                                    fill_rect(
                                        &mut buf,
                                        w,
                                        h,
                                        corner_radius.value,
                                        Px::from_color(fill.value),
                                    );
                                }
                            }
                            if do_stroke {
                                stroke_path(
                                    &mut buf,
                                    StrokePathArgs {
                                        path_data: &shaped_svg,
                                        nib,
                                        col: Px::from_color(sc),
                                        origin: Vec2::ZERO,
                                        style,
                                        mask,
                                        profile: width_profile,
                                    },
                                );
                            }
                        }
                    }
                }
                ShapeType::Ellipse {
                    fill,
                    fill_gradient,
                    stroke,
                    stroke_width,
                    stroke_position,
                    line_cap,
                    line_join,
                    dash,
                    dash_gap,
                    dash_offset,
                    width_profile,
                    ..
                } => {
                    // Same trim routing as Rectangle (see above).
                    let style = StrokeStyle::from_shape(
                        line_cap,
                        line_join,
                        dash.value,
                        dash_gap.value,
                        dash_offset.value,
                    );
                    let pos = StrokePosition::from_str(stroke_position);
                    let nib = stroke_width.value.max(0.0);
                    let do_fill = fill.value.a > 0.0;
                    let do_stroke = nib > 0.0 && (stroke.value.a > 0.0 || fill.value.a > 0.0);
                    let sc = if stroke.value.a > 0.0 {
                        stroke.value
                    } else {
                        fill.value
                    };
                    let pad = pos.pad(nib);
                    let (sw, sh) = ((w - 2.0 * pad).max(2.0), (h - 2.0 * pad).max(2.0));
                    let base =
                        project::Path::ellipse(pad + sw / 2.0, pad + sh / 2.0, sw / 2.0, sh / 2.0);
                    let use_path = pad > 0.0 || has_trim_path(&layer.effects);
                    let shaped_svg = if use_path {
                        apply_trim_only(&base, &layer.effects).to_svg()
                    } else {
                        base.to_svg()
                    };
                    let mask = match pos {
                        StrokePosition::Center => StrokeMask::None,
                        StrokePosition::Inner => {
                            if use_path {
                                StrokeMask::Path {
                                    svg: &shaped_svg,
                                    origin: Vec2::ZERO,
                                    inner: true,
                                }
                            } else {
                                StrokeMask::Ellipse {
                                    rx: w / 2.0,
                                    ry: h / 2.0,
                                    inner: true,
                                }
                            }
                        }
                        StrokePosition::Outer => StrokeMask::Path {
                            svg: &shaped_svg,
                            origin: Vec2::ZERO,
                            inner: false,
                        },
                    };
                    match fill_gradient {
                        Some(gradient) => {
                            if do_fill {
                                if use_path {
                                    fill_path_gradient(
                                        &mut buf,
                                        &shaped_svg,
                                        gradient,
                                        Vec2::ZERO,
                                        (sw, sh),
                                    );
                                } else {
                                    fill_ellipse_gradient(&mut buf, w / 2.0, h / 2.0, gradient);
                                }
                            }
                            if do_stroke {
                                stroke_path_gradient(
                                    &mut buf,
                                    StrokePathGradientArgs {
                                        path_data: &shaped_svg,
                                        nib,
                                        gradient,
                                        origin: Vec2::ZERO,
                                        frame_size: (sw, sh),
                                        style,
                                        mask,
                                        profile: width_profile,
                                    },
                                );
                            }
                        }
                        None => {
                            if do_fill {
                                if use_path {
                                    fill_path(
                                        &mut buf,
                                        &shaped_svg,
                                        Px::from_color(fill.value),
                                        Vec2::ZERO,
                                    );
                                } else {
                                    fill_ellipse(
                                        &mut buf,
                                        w / 2.0,
                                        h / 2.0,
                                        Px::from_color(fill.value),
                                    );
                                }
                            }
                            if do_stroke {
                                stroke_path(
                                    &mut buf,
                                    StrokePathArgs {
                                        path_data: &shaped_svg,
                                        nib,
                                        col: Px::from_color(sc),
                                        origin: Vec2::ZERO,
                                        style,
                                        mask,
                                        profile: width_profile,
                                    },
                                );
                            }
                        }
                    }
                }
                ShapeType::Path {
                    path_data,
                    fill,
                    fill_gradient,
                    stroke,
                    stroke_width,
                    stroke_position,
                    line_cap,
                    line_join,
                    dash,
                    dash_gap,
                    dash_offset,
                    width_profile,
                    ..
                } => {
                    // Vector path effects run pre-flatten on the parsed
                    // path; re-serialize for the SVG-string rasterizers.
                    let shaped = apply_path_fx(&project::Path::from_svg(path_data), &layer.effects);
                    let shaped_svg = shaped.to_svg();
                    // Transparent stroke = legacy look (outline in the fill
                    // color); width 0 (or transparent fill+stroke) skips.
                    let style = StrokeStyle::from_shape(
                        line_cap,
                        line_join,
                        dash.value,
                        dash_gap.value,
                        dash_offset.value,
                    );
                    let pos = StrokePosition::from_str(stroke_position);
                    let nib = stroke_width.value.max(0.0);
                    let do_fill = fill.value.a > 0.0;
                    let do_stroke = nib > 0.0 && (stroke.value.a > 0.0 || fill.value.a > 0.0);
                    // Outer strokes reach past the fixed 8px frame pad:
                    // grow it by the nib (layer_base_dims/local_box use the
                    // same pad via path_frame_padded, so boxes stay exact).
                    let (origin, fw, fh) = match shaped.frame(8.0 + pos.pad(nib)) {
                        Some((origin, size)) => (origin, size.x, size.y),
                        None => (Vec2::ZERO, 400.0, 300.0),
                    };
                    // Inner/outer only make sense on closed paths.
                    let mask = match (pos, shaped.closed) {
                        (StrokePosition::Inner, true) => StrokeMask::Path {
                            svg: &shaped_svg,
                            origin,
                            inner: true,
                        },
                        (StrokePosition::Outer, true) => StrokeMask::Path {
                            svg: &shaped_svg,
                            origin,
                            inner: false,
                        },
                        _ => StrokeMask::None,
                    };
                    match fill_gradient {
                        Some(gradient) => {
                            if do_fill {
                                fill_path_gradient(
                                    &mut buf,
                                    &shaped_svg,
                                    gradient,
                                    origin,
                                    (fw, fh),
                                );
                            }
                            if do_stroke {
                                stroke_path_gradient(
                                    &mut buf,
                                    StrokePathGradientArgs {
                                        path_data: &shaped_svg,
                                        nib,
                                        gradient,
                                        origin,
                                        frame_size: (fw, fh),
                                        style,
                                        mask,
                                        profile: width_profile,
                                    },
                                );
                            }
                        }
                        None => {
                            if do_fill {
                                fill_path(
                                    &mut buf,
                                    &shaped_svg,
                                    Px::from_color(fill.value),
                                    origin,
                                );
                            }
                            if do_stroke {
                                let sc = if stroke.value.a > 0.0 {
                                    stroke.value
                                } else {
                                    fill.value
                                };
                                stroke_path(
                                    &mut buf,
                                    StrokePathArgs {
                                        path_data: &shaped_svg,
                                        nib,
                                        col: Px::from_color(sc),
                                        origin,
                                        style,
                                        mask,
                                        profile: width_profile,
                                    },
                                );
                            }
                        }
                    }
                }
            }
            Some(buf)
        }
        LayerSource::Text {
            text,
            font_family,
            font_size,
            fill_color,
            fill_gradient,
            weight,
            italic,
            tracking,
            leading,
            align,
            all_caps,
            stroke_width,
            stroke_color,
            stroke_gradient,
            baseline_shift,
            box_width,
            text_path,
            stroke_position,
            paint_order,
            ..
        } => {
            // Effective outline: TextOutline effect wins over native stroke.
            let mut sw = stroke_width.value.max(0.0);
            let mut sc = stroke_color.value;
            let mut so = 0.0f32;
            let mut outline_override = false;
            for eff in &layer.effects {
                if !eff.enabled {
                    continue;
                }
                if let EvaluatedEffectType::TextOutline {
                    width,
                    color,
                    offset,
                } = &eff.effect_type
                {
                    sw = (*width).max(0.0);
                    sc = *color;
                    so = *offset;
                    outline_override = true;
                    break;
                }
            }
            let mut bevel = None;
            for eff in &layer.effects {
                if !eff.enabled {
                    continue;
                }
                if let EvaluatedEffectType::TextBevel { strength, softness } = &eff.effect_type {
                    if *strength > 0.5 {
                        bevel = Some((*strength, *softness));
                    }
                    break;
                }
            }
            let spec = TextSpec {
                text: &text.value,
                family: font_family,
                size: font_size.value,
                fill: Px::from_color(fill_color.value),
                fill_gradient: fill_gradient.as_ref().map(|p| p.value.clone()),
                weight: *weight,
                italic: *italic,
                tracking: tracking.value,
                leading: leading.value,
                align: *align,
                all_caps: *all_caps,
                stroke_w: sw,
                stroke_col: Px::from_color(sc),
                // An overriding outline effect replaces the native stroke
                // (and its gradient) with a flat color.
                stroke_gradient: if outline_override {
                    None
                } else {
                    stroke_gradient.as_ref().map(|p| p.value.clone())
                },
                stroke_pos: StrokePos::from_label(stroke_position),
                stroke_fill_over: !paint_order.eq_ignore_ascii_case("stroke over fill"),
                stroke_offset: so,
                baseline_shift: baseline_shift.value,
                box_w: box_width.value,
                bevel,
            };
            // Text-on-path flows glyphs along the shared path (origin-aware
            // placement); straight text centers ink in the estimate box.
            if let Some(path) = text_path {
                let (tbuf, _ink, (pox, poy)) = super::text::raster_text_on_path(&spec, path);
                let mut out =
                    FloatBuf::clear(base_w.ceil().max(1.0) as u32, base_h.ceil().max(1.0) as u32);
                // Origin-aware placement (no centering): buffer pixel (i,j)
                // is layer-local (ox+i, oy+j), so sample at (x-ox, y-oy).
                for y in 0..out.h {
                    for x in 0..out.w {
                        let s = tbuf.sample(x as f32 - pox, y as f32 - poy);
                        if s.a > 0.003 {
                            out.px[(y * out.w + x) as usize] = s;
                        }
                    }
                }
                return Some(out);
            }
            // Check for active TextSplitAnimator effect
            let mut split_params = None;
            for eff in &layer.effects {
                if !eff.enabled {
                    continue;
                }
                if let EvaluatedEffectType::TextSplitAnimator {
                    split_by,
                    order,
                    random_seed,
                    progress,
                    spread,
                    lock_layout,
                    easing,
                    offset_position,
                    offset_rotation,
                    offset_opacity,
                    anchor_alignment,
                } = &eff.effect_type
                {
                    split_params = Some(super::text::TextSplitParams {
                        split_by: *split_by,
                        order: *order,
                        random_seed: *random_seed,
                        progress: *progress,
                        spread: *spread,
                        lock_layout: *lock_layout,
                        easing: *easing,
                        offset_position: *offset_position,
                        offset_rotation: *offset_rotation,
                        offset_opacity: *offset_opacity,
                        anchor_alignment: *anchor_alignment,
                    });
                    break;
                }
            }
            if let Some(sp) = split_params {
                let (tbuf, ink) = super::text::raster_text_split(&spec, &sp);
                let (ix0, iy0, ix1, iy1) = ink;
                let mut out =
                    FloatBuf::clear(base_w.ceil().max(1.0) as u32, base_h.ceil().max(1.0) as u32);
                if ix1 > ix0 && iy1 > iy0 {
                    let dx = (base_w - (ix1 - ix0)) / 2.0 - ix0;
                    let dy = (base_h - (iy1 - iy0)) / 2.0 - iy0;
                    for y in 0..out.h {
                        for x in 0..out.w {
                            let s = tbuf.sample(x as f32 - dx, y as f32 - dy);
                            if s.a > 0.003 {
                                out.px[(y * out.w + x) as usize] = s;
                            }
                        }
                    }
                }
                return Some(out);
            }

            let (tbuf, ink) = raster_text(&spec);
            // Center the ink in the estimate box (mirrors the old
            // flex-center div layout and the anchor math exactly).
            let (ix0, iy0, ix1, iy1) = ink;
            let mut out =
                FloatBuf::clear(base_w.ceil().max(1.0) as u32, base_h.ceil().max(1.0) as u32);
            if ix1 > ix0 && iy1 > iy0 {
                let dx = (base_w - (ix1 - ix0)) / 2.0 - ix0;
                let dy = (base_h - (iy1 - iy0)) / 2.0 - iy0;
                for y in 0..out.h {
                    for x in 0..out.w {
                        let s = tbuf.sample(x as f32 - dx, y as f32 - dy);
                        if s.a > 0.003 {
                            out.px[(y * out.w + x) as usize] = s;
                        }
                    }
                }
            }
            Some(out)
        }
        LayerSource::Image { .. } => None, // decoded at blit (native res)
        LayerSource::Video { .. } => {
            // Slate placeholder for footage without a decoder here.
            let mut buf =
                FloatBuf::clear(base_w.ceil().max(1.0) as u32, base_h.ceil().max(1.0) as u32);
            let p = Px {
                r: 0.06,
                g: 0.08,
                b: 0.16,
                a: 1.0,
            };
            for px in buf.px.iter_mut() {
                *px = p;
            }
            Some(buf)
        }
        _ => None,
    }
}

/// Cache key for a layer raster (content + frame + output size).
pub fn layer_cache_key(
    layer: &EvaluatedLayer,
    frame: i64,
    out_w: u32,
    out_h: u32,
    playing: bool,
    backdrop_hash: u64,
) -> u64 {
    let mut h = DefaultHasher::new();
    let is_adjustment = matches!(&layer.source, LayerSource::Adjustment);
    layer.id.hash(&mut h);
    out_w.hash(&mut h);
    out_h.hash(&mut h);
    playing.hash(&mut h);
    if is_adjustment || layer.blend_mode != BlendMode::Normal {
        backdrop_hash.hash(&mut h);
    }
    // Time-varying Shader Lab (`time`/`frame` uniforms) and Adjustment layers
    // (which post-process temporal underlying animations) invalidate per frame;
    // everything else keys off evaluated values below. This avoids
    // the old `format!("{:?}")` whose AST dumps cost milliseconds per
    // layer per tick during drags.
    let time_varying = is_adjustment
        || matches!(&layer.source, LayerSource::Video { .. })
        || layer
            .effects
            .iter()
            .any(|e| e.enabled && matches!(&e.effect_type, EvaluatedEffectType::ShaderLab { .. }));
    (if time_varying { frame } else { 0 }).hash(&mut h);
    // Evaluated transform. Only the linear part (a/b/c/d) affects pixels:
    // pure translation merely shifts the AABB, and the raster is relative
    // to the box origin — so move-drags hit the cache and cost only a
    // GPU-side relayout instead of a re-raster + PNG round-trip. Local
    // position/scale/rotation/anchor are covered transitively: anything
    // that changes pixels also changes the world linear part (or the
    // effects hash below).
    let wm = layer.world_matrix();
    for v in [wm.a, wm.b, wm.c, wm.d] {
        v.to_bits().hash(&mut h);
    }
    for v in [
        layer.transform.position_z,
        layer.transform.anchor_z,
        layer.transform.rotation_x,
        layer.transform.rotation_y,
    ] {
        v.to_bits().hash(&mut h);
    }
    if is_adjustment || layer.blend_mode != BlendMode::Normal {
        wm.tx.to_bits().hash(&mut h);
        wm.ty.to_bits().hash(&mut h);
    }
    layer.effective_opacity.to_bits().hash(&mut h);
    (layer.blend_mode as u8).hash(&mut h);
    layer.is_visible.hash(&mut h);
    // Source content.
    match &layer.source {
        LayerSource::Solid {
            color,
            width,
            height,
            fill_gradient,
            ..
        } => {
            0u8.hash(&mut h);
            color_hash(&color.value, &mut h);
            width.hash(&mut h);
            height.hash(&mut h);
            gradient_hash(fill_gradient, &mut h);
        }
        LayerSource::Image { asset_id } => {
            1u8.hash(&mut h);
            asset_id.hash(&mut h);
        }
        LayerSource::Video { asset_id, .. } => {
            2u8.hash(&mut h);
            asset_id.hash(&mut h);
        }
        LayerSource::Text {
            text,
            font_family,
            font_size,
            fill_color,
            fill_gradient,
            weight,
            italic,
            tracking,
            leading,
            align,
            all_caps,
            stroke_width,
            stroke_color,
            stroke_gradient,
            baseline_shift,
            box_width,
            text_path,
            stroke_position,
            paint_order,
            ..
        } => {
            3u8.hash(&mut h);
            text.value.hash(&mut h);
            font_family.hash(&mut h);
            font_size.value.to_bits().hash(&mut h);
            color_hash(&fill_color.value, &mut h);
            gradient_hash(fill_gradient, &mut h);
            weight.hash(&mut h);
            italic.hash(&mut h);
            tracking.value.to_bits().hash(&mut h);
            leading.value.to_bits().hash(&mut h);
            (*align as u8).hash(&mut h);
            all_caps.hash(&mut h);
            stroke_width.value.to_bits().hash(&mut h);
            color_hash(&stroke_color.value, &mut h);
            gradient_hash(stroke_gradient, &mut h);
            stroke_position.hash(&mut h);
            paint_order.hash(&mut h);
            baseline_shift.value.to_bits().hash(&mut h);
            box_width.value.to_bits().hash(&mut h);
            if let Some(path) = text_path {
                path.closed.hash(&mut h);
                for pt in &path.points {
                    pt.pos.x.to_bits().hash(&mut h);
                    pt.pos.y.to_bits().hash(&mut h);
                    pt.in_tan.x.to_bits().hash(&mut h);
                    pt.in_tan.y.to_bits().hash(&mut h);
                    pt.out_tan.x.to_bits().hash(&mut h);
                    pt.out_tan.y.to_bits().hash(&mut h);
                    (pt.kind as u8).hash(&mut h);
                }
            }
        }
        LayerSource::Shape { shape_type } => match shape_type {
            ShapeType::Rectangle {
                width,
                height,
                corner_radius,
                fill,
                fill_gradient,
                stroke,
                stroke_width,
                stroke_position,
                line_cap,
                line_join,
                dash,
                dash_gap,
                dash_offset,
                width_profile,
                ..
            } => {
                4u8.hash(&mut h);
                width.value.to_bits().hash(&mut h);
                height.value.to_bits().hash(&mut h);
                corner_radius.value.to_bits().hash(&mut h);
                color_hash(&fill.value, &mut h);
                gradient_hash(fill_gradient, &mut h);
                shape_stroke_hash(ShapeStrokeHashArgs {
                    stroke,
                    stroke_width,
                    stroke_position,
                    line_cap,
                    line_join,
                    dash,
                    dash_gap,
                    dash_offset,
                    profile: width_profile,
                    h: &mut h,
                });
            }
            ShapeType::Ellipse {
                radius_x,
                radius_y,
                fill,
                fill_gradient,
                stroke,
                stroke_width,
                stroke_position,
                line_cap,
                line_join,
                dash,
                dash_gap,
                dash_offset,
                width_profile,
                ..
            } => {
                5u8.hash(&mut h);
                radius_x.value.to_bits().hash(&mut h);
                radius_y.value.to_bits().hash(&mut h);
                color_hash(&fill.value, &mut h);
                gradient_hash(fill_gradient, &mut h);
                shape_stroke_hash(ShapeStrokeHashArgs {
                    stroke,
                    stroke_width,
                    stroke_position,
                    line_cap,
                    line_join,
                    dash,
                    dash_gap,
                    dash_offset,
                    profile: width_profile,
                    h: &mut h,
                });
            }
            ShapeType::Path {
                path_data,
                fill,
                fill_gradient,
                stroke,
                stroke_width,
                stroke_position,
                line_cap,
                line_join,
                dash,
                dash_gap,
                dash_offset,
                width_profile,
                ..
            } => {
                6u8.hash(&mut h);
                path_data.hash(&mut h);
                color_hash(&fill.value, &mut h);
                gradient_hash(fill_gradient, &mut h);
                shape_stroke_hash(ShapeStrokeHashArgs {
                    stroke,
                    stroke_width,
                    stroke_position,
                    line_cap,
                    line_join,
                    dash,
                    dash_gap,
                    dash_offset,
                    profile: width_profile,
                    h: &mut h,
                });
            }
        },
        LayerSource::Adjustment => {
            7u8.hash(&mut h);
        }
        _ => {
            8u8.hash(&mut h);
        }
    }
    // Effects: identity + on/off + scalar/color params.
    for eff in &layer.effects {
        eff.id.hash(&mut h);
        eff.enabled.hash(&mut h);
        effect_hash(&eff.effect_type, &mut h);
        // Graph edits must invalidate (rare shape → one Debug hash is fine;
        // every other effect stays Debug-free in this hot key).
        if let EvaluatedEffectType::NodeGraph {} = &eff.effect_type {
            if let Some(graph) = &eff.graph {
                format!("{:?}", graph).hash(&mut h);
            }
        }
    }
    // Masks: identity + on/off + path + shaped params + mode + transform.
    for mask in &layer.masks {
        mask.id.hash(&mut h);
        mask.enabled.hash(&mut h);
        (mask.mode as u8).hash(&mut h);
        for pt in &mask.path.points {
            pt.pos.x.to_bits().hash(&mut h);
            pt.pos.y.to_bits().hash(&mut h);
            pt.in_tan.x.to_bits().hash(&mut h);
            pt.in_tan.y.to_bits().hash(&mut h);
            pt.out_tan.x.to_bits().hash(&mut h);
            pt.out_tan.y.to_bits().hash(&mut h);
            (pt.kind as u8).hash(&mut h);
        }
        mask.path.closed.hash(&mut h);
        mask.opacity.to_bits().hash(&mut h);
        mask.feather.to_bits().hash(&mut h);
        mask.expansion.to_bits().hash(&mut h);
        mask.invert.hash(&mut h);
        let tm = &mask.transform;
        for v in [
            tm.position.x,
            tm.position.y,
            tm.scale.x,
            tm.scale.y,
            tm.rotation,
            tm.anchor_point.x,
            tm.anchor_point.y,
        ] {
            v.to_bits().hash(&mut h);
        }
        let lm = &mask.transform.local_matrix;
        for v in [lm.a, lm.b, lm.c, lm.d, lm.tx, lm.ty] {
            v.to_bits().hash(&mut h);
        }
    }
    h.finish()
}

fn color_hash(c: &Color, h: &mut DefaultHasher) {
    c.r.to_bits().hash(h);
    c.g.to_bits().hash(h);
    c.b.to_bits().hash(h);
    c.a.to_bits().hash(h);
}

/// Stroke-affecting shape values for the layer cache key: without these,
/// stroke edits hash identically and the viewer serves stale bitmaps.
struct ShapeStrokeHashArgs<'a> {
    stroke: &'a project::Property<Color>,
    stroke_width: &'a project::Property<f32>,
    stroke_position: &'a str,
    line_cap: &'a str,
    line_join: &'a str,
    dash: &'a project::Property<f32>,
    dash_gap: &'a project::Property<f32>,
    dash_offset: &'a project::Property<f32>,
    profile: &'a [project::ProfilePoint],
    h: &'a mut DefaultHasher,
}

fn shape_stroke_hash(args: ShapeStrokeHashArgs<'_>) {
    let ShapeStrokeHashArgs {
        stroke,
        stroke_width,
        stroke_position,
        line_cap,
        line_join,
        dash,
        dash_gap,
        dash_offset,
        profile,
        h,
    } = args;
    color_hash(&stroke.value, h);
    stroke_width.value.to_bits().hash(h);
    stroke_position.hash(h);
    line_cap.hash(h);
    line_join.hash(h);
    dash.value.to_bits().hash(h);
    dash_gap.value.to_bits().hash(h);
    dash_offset.value.to_bits().hash(h);
    profile.len().hash(h);
    for p in profile {
        p.x.to_bits().hash(h);
        p.y.to_bits().hash(h);
    }
}

fn gradient_hash(g: &Option<project::Property<project::FillGradient>>, h: &mut DefaultHasher) {
    match g {
        Some(grad) => {
            1u8.hash(h);
            (grad.value.gradient_type as u8).hash(h);
            grad.value.angle.to_bits().hash(h);
            for stop in &grad.value.stops {
                stop.offset.to_bits().hash(h);
                color_hash(&stop.color, h);
            }
        }
        None => 0u8.hash(h),
    }
}

fn effect_hash(fx: &EvaluatedEffectType, h: &mut DefaultHasher) {
    // Discriminant first so types never collide.
    let disc: u8 = match fx {
        EvaluatedEffectType::GaussianBlur { .. } => 1,
        EvaluatedEffectType::BrightnessContrast { .. } => 2,
        EvaluatedEffectType::Tint { .. } => 3,
        EvaluatedEffectType::Invert { .. } => 4,
        EvaluatedEffectType::DropShadow { .. } => 5,
        EvaluatedEffectType::OuterGlow { .. } => 27,
        EvaluatedEffectType::GlslShader { .. } => 6,
        EvaluatedEffectType::DisplacementMap { .. } => 7,
        EvaluatedEffectType::ChromaKey { .. } => 8,
        EvaluatedEffectType::LumaKey { .. } => 9,
        EvaluatedEffectType::SwapColor { .. } => 26,
        EvaluatedEffectType::NoiseGenerator { .. } => 10,
        EvaluatedEffectType::ShaderLab { .. } => 11,
        EvaluatedEffectType::Checkerboard { .. } => 12,
        EvaluatedEffectType::GradientRamp { .. } => 13,
        EvaluatedEffectType::Perspective { .. } => 14,
        EvaluatedEffectType::TextOutline { .. } => 15,
        EvaluatedEffectType::TextBevel { .. } => 16,
        EvaluatedEffectType::TextSplitAnimator { .. } => 28,
        EvaluatedEffectType::Bloom { .. } => 17,
        EvaluatedEffectType::Tiler { .. } => 18,
        EvaluatedEffectType::Warp { .. } => 19,
        EvaluatedEffectType::Puppet { .. } => 29,
        EvaluatedEffectType::Exposure { .. } => 20,
        EvaluatedEffectType::Vibrance { .. } => 21,
        EvaluatedEffectType::Levels { .. } => 22,
        EvaluatedEffectType::HueSaturation { .. } => 23,
        EvaluatedEffectType::Sharpen { .. } => 24,
        EvaluatedEffectType::Vignette { .. } => 25,
        EvaluatedEffectType::CelShading { .. } => 30,
        EvaluatedEffectType::OilPaint { .. } => 31,
        EvaluatedEffectType::MatchColor { .. } => 36,
        EvaluatedEffectType::MatchLight { .. } => 37,
        EvaluatedEffectType::InnerGlow { .. } => 38,
        EvaluatedEffectType::InnerShadow { .. } => 42,
        EvaluatedEffectType::Dither { .. } => 39,
        EvaluatedEffectType::RimLight { .. } => 40,
        EvaluatedEffectType::Curves { .. } => 35,
        EvaluatedEffectType::TrimPath { .. } => 32,
        EvaluatedEffectType::SinePath { .. } => 33,
        EvaluatedEffectType::InstancePath { .. } => 34,
        EvaluatedEffectType::Stock { plugin, .. } => 100 + *plugin as u8,
        EvaluatedEffectType::NodeGraph {} => 41,
    };
    disc.hash(h);
    match fx {
        EvaluatedEffectType::GaussianBlur { radius } => radius.to_bits().hash(h),
        EvaluatedEffectType::BrightnessContrast {
            brightness,
            contrast,
        } => {
            brightness.to_bits().hash(h);
            contrast.to_bits().hash(h);
        }
        EvaluatedEffectType::Tint {
            map_black,
            map_white,
            amount,
        } => {
            color_hash(map_black, h);
            color_hash(map_white, h);
            amount.to_bits().hash(h);
        }
        EvaluatedEffectType::Invert { amount } => amount.to_bits().hash(h),
        EvaluatedEffectType::InnerGlow {
            size,
            intensity,
            color,
            blend,
        } => {
            size.to_bits().hash(h);
            intensity.to_bits().hash(h);
            color_hash(color, h);
            (*blend as u8).hash(h);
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
            distance.to_bits().hash(h);
            angle.to_bits().hash(h);
            size.to_bits().hash(h);
            smoothness.to_bits().hash(h);
            intensity.to_bits().hash(h);
            color_hash(color, h);
            (*blend as u8).hash(h);
        }
        EvaluatedEffectType::Dither { amount, levels } => {
            amount.to_bits().hash(h);
            levels.to_bits().hash(h);
        }
        EvaluatedEffectType::RimLight {
            mode,
            direction,
            width,
            color,
            intensity,
            blend,
        } => {
            (*mode as u8).hash(h);
            direction.to_bits().hash(h);
            width.to_bits().hash(h);
            color_hash(color, h);
            intensity.to_bits().hash(h);
            (*blend as u8).hash(h);
        }
        EvaluatedEffectType::MatchColor {
            reference_layer,
            amount,
            ref_shadow,
            ref_mid,
            ref_high,
            src_shadow,
            src_mid,
            src_high,
        }
        | EvaluatedEffectType::MatchLight {
            reference_layer,
            amount,
            ref_shadow,
            ref_mid,
            ref_high,
            src_shadow,
            src_mid,
            src_high,
        } => {
            reference_layer.hash(h);
            amount.to_bits().hash(h);
            color_hash(ref_shadow, h);
            color_hash(ref_mid, h);
            color_hash(ref_high, h);
            color_hash(src_shadow, h);
            color_hash(src_mid, h);
            color_hash(src_high, h);
        }
        EvaluatedEffectType::DropShadow {
            distance,
            angle,
            softness,
            opacity,
            color,
        } => {
            distance.to_bits().hash(h);
            angle.to_bits().hash(h);
            softness.to_bits().hash(h);
            opacity.to_bits().hash(h);
            color_hash(color, h);
        }
        EvaluatedEffectType::OuterGlow {
            size,
            spread,
            opacity,
            color,
            range,
        } => {
            size.to_bits().hash(h);
            spread.to_bits().hash(h);
            opacity.to_bits().hash(h);
            color_hash(color, h);
            range.to_bits().hash(h);
        }
        EvaluatedEffectType::GlslShader {
            code,
            param1,
            param2,
            param3,
            param4,
        } => {
            code.hash(h);
            param1.to_bits().hash(h);
            param2.to_bits().hash(h);
            param3.to_bits().hash(h);
            param4.to_bits().hash(h);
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
            max_horizontal.to_bits().hash(h);
            max_vertical.to_bits().hash(h);
            source_mode.to_bits().hash(h);
            channel_h.to_bits().hash(h);
            channel_v.to_bits().hash(h);
            map_scale.to_bits().hash(h);
            wrap.to_bits().hash(h);
            evolution.to_bits().hash(h);
        }
        EvaluatedEffectType::ChromaKey {
            key_color,
            tolerance,
            feather,
        } => {
            color_hash(key_color, h);
            tolerance.to_bits().hash(h);
            feather.to_bits().hash(h);
        }
        EvaluatedEffectType::LumaKey { threshold, feather } => {
            threshold.to_bits().hash(h);
            feather.to_bits().hash(h);
        }
        EvaluatedEffectType::SwapColor {
            from_color,
            to_color,
            tolerance,
            feather,
        } => {
            color_hash(from_color, h);
            color_hash(to_color, h);
            tolerance.to_bits().hash(h);
            feather.to_bits().hash(h);
        }
        EvaluatedEffectType::NoiseGenerator { amount, monochrome } => {
            amount.to_bits().hash(h);
            monochrome.hash(h);
        }
        EvaluatedEffectType::ShaderLab {
            source_hash,
            values,
            ..
        } => {
            source_hash.hash(h);
            let mut names: Vec<&String> = values.keys().collect();
            names.sort();
            for n in names {
                n.hash(h);
                shader_value_hash(&values[n], h);
            }
        }
        EvaluatedEffectType::Checkerboard {
            size,
            color_a,
            color_b,
        } => {
            size.to_bits().hash(h);
            color_hash(color_a, h);
            color_hash(color_b, h);
        }
        EvaluatedEffectType::GradientRamp {
            gradient,
            center_x,
            center_y,
            radius,
            dither,
            fill_alpha,
        } => {
            (gradient.gradient_type as u8).hash(h);
            gradient.angle.to_bits().hash(h);
            center_x.to_bits().hash(h);
            center_y.to_bits().hash(h);
            radius.to_bits().hash(h);
            dither.to_bits().hash(h);
            fill_alpha.hash(h);
            for stop in &gradient.stops {
                stop.offset.to_bits().hash(h);
                color_hash(&stop.color, h);
            }
        }
        EvaluatedEffectType::Perspective { skew_x, skew_y } => {
            skew_x.to_bits().hash(h);
            skew_y.to_bits().hash(h);
        }
        EvaluatedEffectType::TextOutline {
            width,
            color,
            offset,
        } => {
            width.to_bits().hash(h);
            color_hash(color, h);
            offset.to_bits().hash(h);
        }
        EvaluatedEffectType::TextBevel { strength, softness } => {
            strength.to_bits().hash(h);
            softness.to_bits().hash(h);
        }
        EvaluatedEffectType::Bloom { intensity, radius } => {
            intensity.to_bits().hash(h);
            radius.to_bits().hash(h);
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
            tiles_x.to_bits().hash(h);
            tiles_y.to_bits().hash(h);
            mode.index().hash(h);
            mirror.hash(h);
            offset_x.to_bits().hash(h);
            offset_y.to_bits().hash(h);
            cell.index().hash(h);
            seed.to_bits().hash(h);
            amount.to_bits().hash(h);
        }
        EvaluatedEffectType::Warp {
            amount,
            scale,
            cols,
            rows,
            pins,
        } => {
            amount.to_bits().hash(h);
            scale.to_bits().hash(h);
            cols.to_bits().hash(h);
            rows.to_bits().hash(h);
            for pin in pins {
                pin.dx.to_bits().hash(h);
                pin.dy.to_bits().hash(h);
            }
        }
        EvaluatedEffectType::Puppet {
            expansion,
            stiffness,
            pins,
        } => {
            expansion.to_bits().hash(h);
            stiffness.to_bits().hash(h);
            for pin in pins {
                pin.x.to_bits().hash(h);
                pin.y.to_bits().hash(h);
                pin.dx.to_bits().hash(h);
                pin.dy.to_bits().hash(h);
            }
        }
        EvaluatedEffectType::Exposure { exposure } => exposure.to_bits().hash(h),
        EvaluatedEffectType::Vibrance { vibrance } => vibrance.to_bits().hash(h),
        EvaluatedEffectType::Levels {
            input_black,
            input_white,
            gamma,
            output_black,
            output_white,
        } => {
            input_black.to_bits().hash(h);
            input_white.to_bits().hash(h);
            gamma.to_bits().hash(h);
            output_black.to_bits().hash(h);
            output_white.to_bits().hash(h);
        }
        EvaluatedEffectType::HueSaturation {
            hue_shift,
            saturation,
            lightness,
        } => {
            hue_shift.to_bits().hash(h);
            saturation.to_bits().hash(h);
            lightness.to_bits().hash(h);
        }
        EvaluatedEffectType::Sharpen { amount, radius } => {
            amount.to_bits().hash(h);
            radius.to_bits().hash(h);
        }
        EvaluatedEffectType::Vignette { amount, softness } => {
            amount.to_bits().hash(h);
            softness.to_bits().hash(h);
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
            levels.to_bits().hash(h);
            edge.to_bits().hash(h);
            highlight_intensity.to_bits().hash(h);
            shadow_intensity.to_bits().hash(h);
            color_hash(highlight_tint, h);
            highlight_tint_amount.to_bits().hash(h);
            color_hash(shadow_tint, h);
            shadow_tint_amount.to_bits().hash(h);
        }
        EvaluatedEffectType::OilPaint { radius, amount } => {
            radius.to_bits().hash(h);
            amount.to_bits().hash(h);
        }
        EvaluatedEffectType::Curves { curve } => {
            curve.len().hash(h);
            for p in curve {
                p.x.to_bits().hash(h);
                p.y.to_bits().hash(h);
            }
        }
        EvaluatedEffectType::TrimPath { start, end, offset } => {
            start.to_bits().hash(h);
            end.to_bits().hash(h);
            offset.to_bits().hash(h);
        }
        EvaluatedEffectType::SinePath {
            amplitude,
            frequency,
            phase,
        } => {
            amplitude.to_bits().hash(h);
            frequency.to_bits().hash(h);
            phase.to_bits().hash(h);
        }
        EvaluatedEffectType::InstancePath {
            count,
            spread,
            offset,
            follow,
            scale,
        } => {
            count.to_bits().hash(h);
            spread.to_bits().hash(h);
            offset.to_bits().hash(h);
            follow.to_bits().hash(h);
            scale.to_bits().hash(h);
        }
        EvaluatedEffectType::Stock { params, colors, .. } => {
            params.len().hash(h);
            for v in params {
                v.to_bits().hash(h);
            }
            for c in colors {
                color_hash(c, h);
            }
        }
        EvaluatedEffectType::NodeGraph {} => {}
        EvaluatedEffectType::TextSplitAnimator {
            split_by,
            order,
            random_seed,
            progress,
            spread,
            lock_layout,
            easing,
            offset_position,
            offset_rotation,
            offset_opacity,
            anchor_alignment,
        } => {
            split_by.index().hash(h);
            order.index().hash(h);
            random_seed.hash(h);
            progress.to_bits().hash(h);
            spread.to_bits().hash(h);
            lock_layout.hash(h);
            easing.index().hash(h);
            offset_position.x.to_bits().hash(h);
            offset_position.y.to_bits().hash(h);
            offset_rotation.to_bits().hash(h);
            offset_opacity.to_bits().hash(h);
            anchor_alignment.x.to_bits().hash(h);
            anchor_alignment.y.to_bits().hash(h);
        }
    }
}

fn shader_value_hash(v: &project::ShaderParamValue, h: &mut DefaultHasher) {
    use project::ShaderParamValue as SPV;
    match v {
        SPV::Float(x) => {
            0u8.hash(h);
            x.to_bits().hash(h);
        }
        SPV::Int(x) => {
            1u8.hash(h);
            x.hash(h);
        }
        SPV::Bool(x) => {
            2u8.hash(h);
            x.hash(h);
        }
        SPV::Vec2(a) => {
            3u8.hash(h);
            for x in a {
                x.to_bits().hash(h);
            }
        }
        SPV::Vec3(a) => {
            4u8.hash(h);
            for x in a {
                x.to_bits().hash(h);
            }
        }
        SPV::Vec4(a) => {
            5u8.hash(h);
            for x in a {
                x.to_bits().hash(h);
            }
        }
        SPV::Color(c) => {
            6u8.hash(h);
            color_hash(c, h);
        }
    }
}

/// Rasterize one layer into its AABB box (`out_w` x `out_h`, canvas px).
/// Returns the pixmap plus its straight average color. Adjustment layers
/// and fully transparent results yield `empty`.
pub struct RasterizeLayerArgs<'a> {
    pub layer: &'a EvaluatedLayer,
    pub base_w: f32,
    pub base_h: f32,
    pub out_w: u32,
    pub out_h: u32,
    pub comp_w: f32,
    pub comp_h: f32,
    pub backdrop: Color,
    pub backdrop_buf: Option<&'a FloatBuf>,
    pub time_s: f32,
    pub frame: i64,
    pub playing: bool,
    pub duration_s: f32,
    pub assets: &'a HashMap<String, Arc<RgbaImage>>,
    pub stack: Option<&'a compositor::EvaluatedStack>,
}

pub fn rasterize_layer(args: RasterizeLayerArgs<'_>) -> (FloatBuf, Color, bool) {
    let RasterizeLayerArgs {
        layer,
        base_w,
        base_h,
        out_w,
        out_h,
        comp_w,
        comp_h,
        backdrop,
        backdrop_buf,
        time_s,
        frame,
        playing,
        duration_s,
        assets,
        stack,
    } = args;
    let (ow, oh) = (out_w.max(1), out_h.max(1));
    let mut out = FloatBuf::clear(ow, oh);
    let camera = stack.map(|s| s.camera).unwrap_or_default();
    let flat_camera = !layer.transform.is_3d() && camera.is_default();

    // Direct zero-allocation fast-path for uniform solids with no effects, no masks, and axis-aligned transform:
    if let LayerSource::Solid {
        color,
        fill_gradient: None,
        ..
    } = &layer.source
    {
        let has_active_fx = layer.effects.iter().any(|e| e.enabled);
        if !has_active_fx && layer.masks.is_empty() && flat_camera {
            let wm = layer.world_matrix();
            let is_axis_aligned = wm.b.abs() < 1e-4 && wm.c.abs() < 1e-4;
            if is_axis_aligned && layer.blend_mode == BlendMode::Normal {
                let op = layer.effective_opacity.clamp(0.0, 1.0);
                let p = Px {
                    r: color.value.r * op,
                    g: color.value.g * op,
                    b: color.value.b * op,
                    a: color.value.a * op,
                };
                for px in out.px.iter_mut() {
                    *px = p;
                }
                let avg = Color::rgba(p.r, p.g, p.b, p.a);
                let empty = p.a < 0.004;
                return (out, avg, empty);
            }
        }
    }

    // Direct zero-allocation fast-path for non-rounded rectangular shapes with no effects and no masks:
    // skipped when a visible stroke exists (the fill-only blit below
    // cannot draw outlines — the full path in `raster_content` handles it).
    if let LayerSource::Shape {
        shape_type:
            ShapeType::Rectangle {
                corner_radius,
                fill,
                fill_gradient: None,
                stroke,
                stroke_width,
                ..
            },
    } = &layer.source
    {
        let stroked = stroke_width.value > 0.0 && (stroke.value.a > 0.0 || fill.value.a > 0.0);
        if corner_radius.value <= 0.01 && !stroked {
            let has_active_fx = layer.effects.iter().any(|e| e.enabled);
            if !has_active_fx && layer.masks.is_empty() && flat_camera {
                let wm = layer.world_matrix();
                let is_axis_aligned = wm.b.abs() < 1e-4 && wm.c.abs() < 1e-4;
                if is_axis_aligned && layer.blend_mode == BlendMode::Normal {
                    let op = layer.effective_opacity.clamp(0.0, 1.0);
                    let p = Px {
                        r: fill.value.r * op,
                        g: fill.value.g * op,
                        b: fill.value.b * op,
                        a: fill.value.a * op,
                    };
                    for px in out.px.iter_mut() {
                        *px = p;
                    }
                    let avg = Color::rgba(p.r, p.g, p.b, p.a);
                    let empty = p.a < 0.004;
                    return (out, avg, empty);
                }
            }
        }
    }

    if matches!(&layer.source, LayerSource::Adjustment) {
        // If the adjustment layer has zero enabled effects and normal blend mode,
        // it applies no transformations to the composite. Return empty = true so
        // that underlying layers render cleanly and natively without an opaque pass-through bitmap.
        let has_active_fx = layer.effects.iter().any(|e| e.enabled);
        if !has_active_fx && layer.blend_mode == BlendMode::Normal {
            return (out, Color::TRANSPARENT, true);
        }

        let fx = RasterFx {
            time_s,
            frame,
            res_w: comp_w,
            res_h: comp_h,
            duration_s,
            playing,
        };
        // 1. Initial backdrop buffer (either sliced beneath layer, or fallback backdrop color)
        let mut work = if let Some(b) = backdrop_buf {
            if b.w == ow && b.h == oh {
                b.clone()
            } else {
                let mut resized = FloatBuf::clear(ow, oh);
                for y in 0..oh {
                    let sy = (y as f32 / oh as f32) * b.h as f32;
                    for x in 0..ow {
                        let sx = (x as f32 / ow as f32) * b.w as f32;
                        resized.put(x as i32, y as i32, b.sample(sx, sy));
                    }
                }
                resized
            }
        } else {
            let mut fill = FloatBuf::clear(ow, oh);
            let p = Px::from_color(backdrop);
            for px in fill.px.iter_mut() {
                *px = p;
            }
            fill
        };

        let pristine = work.clone();

        // 2. Post-process the backdrop with layer's effects
        apply_adjustment(&mut work, &layer.effects, &fx);

        // 3. Evaluate masks (if any)
        // Masks on an adjustment layer define WHERE the adjustment applies.
        // Inside mask -> adjusted; outside mask -> pristine backdrop.
        let mask_cov = if !layer.masks.is_empty() {
            let sx = ow as f32 / base_w.max(1.0);
            let sy = oh as f32 / base_h.max(1.0);
            let scale_xform = AffineTransform2D::from_scale(Vec2::new(sx, sy));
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

        // 4. Blend adjusted result over pristine backdrop using mask coverage, opacity, and blend mode
        let eff_op = layer.effective_opacity.clamp(0.0, 1.0);
        for y in 0..oh {
            for x in 0..ow {
                let idx = (y * ow + x) as usize;
                let orig = pristine.px[idx];
                let adj = work.px[idx];
                let m = mask_cov.as_ref().map(|cov| cov[idx]).unwrap_or(1.0);
                let alpha = (m * eff_op).clamp(0.0, 1.0);

                if alpha <= 0.001 {
                    out.px[idx] = Px::clear();
                    continue;
                }

                let target_px = if layer.blend_mode == BlendMode::Normal {
                    adj
                } else {
                    let mut b = orig;
                    b.blend_over_at(adj, layer.blend_mode, x as i32, y as i32);
                    b
                };

                out.px[idx] = Px {
                    r: target_px.r * alpha,
                    g: target_px.g * alpha,
                    b: target_px.b * alpha,
                    a: target_px.a * alpha,
                };
            }
        }

        let avg = out.average();
        return (out, avg, false);
    }
    // World map (local -> output px of this AABB box).
    //
    // The output box IS the layer AABB (the viewer shell draws this exact
    // box, stretched to canvas scale), so the local->output scale is
    // `out / bbox` — NOT `out / comp`. Using comp width here shrank every
    // layer's pixels inside its gizmo (e.g. a 300px solid in a 1920px comp
    // rendered ~6x too small).
    // World box from the layer's LOCAL content box. Pen/path shapes live in
    // arbitrary local coords (see `path_frame`), so the box starts at the
    // frame origin — not at (0, 0). `frame_ox/oy` re-bases the world map
    // below so buffer px (0, 0) means local `frame origin`.
    let local_box = layer_local_box(layer, base_w, base_h);
    let render_box = layer_render_box(layer, base_w, base_h);
    let pad = layer_effect_padding(layer, base_w, base_h);
    let (frame_ox, frame_oy) = (local_box.min.x, local_box.min.y);
    let comp_map = match layer_comp_map(layer, &camera) {
        Some(m) => m,
        None => return (out, backdrop, true),
    };
    let bbox = match projected_bbox(&comp_map, &render_box) {
        Some(b) => b,
        None => return (out, backdrop, true),
    };
    let bw = (bbox.max.x - bbox.min.x).max(1e-3);
    let bh = (bbox.max.y - bbox.min.y).max(1e-3);
    let kx = ow as f32 / bw;
    let ky = oh as f32 / bh;
    let fx = RasterFx {
        time_s,
        frame,
        res_w: comp_w,
        res_h: comp_h,
        duration_s,
        playing,
    };
    let Some(content) = raster_layer_content(layer, base_w, base_h, assets) else {
        return (out, backdrop, true);
    };
    // Local effects (masks first — After Effects order: the mask stack
    // shapes alpha before any effect sees pixels). On framed (path) layers
    // the work buffer is frame-relative, so mask paths shift by `-origin`.
    let mut work = content;
    // Fast preview (playback/gestures): evaluate shaped masks at output
    // res with radii scaled by the output/work ratio, then upscale the
    // smooth coverage — full-res filtering per frame is what stalls mask
    // drags and feathered playback. Idle keeps the exact work-space path.
    let out_scale = ((ow as f32 / work.w.max(1) as f32) + (oh as f32 / work.h.max(1) as f32)) * 0.5;
    if playing && out_scale < 0.75 && !layer.masks.is_empty() && flat_camera {
        let wm = layer.world_matrix();
        // Work px -> output px (pre-effect base map; masks apply before
        // effects, so perspective/stock folds stay out of it).
        let base = AffineTransform2D {
            a: wm.a * kx,
            b: wm.b * ky,
            c: wm.c * kx,
            d: wm.d * ky,
            tx: ((wm.a * frame_ox + wm.c * frame_oy + wm.tx) - bbox.min.x) * kx,
            ty: ((wm.b * frame_ox + wm.d * frame_oy + wm.ty) - bbox.min.y) * ky,
        };
        let shift = AffineTransform2D::from_translation(Vec2::new(-frame_ox, -frame_oy));
        let space = base * shift;
        if let Some(cov) =
            crate::mask::evaluate_mask_coverage_mapped(ow, oh, &layer.masks, &space, out_scale)
        {
            crate::mask::apply_scaled_coverage(&mut work, &cov, ow, oh);
        }
    } else if frame_ox != 0.0 || frame_oy != 0.0 {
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
    let (eff_ox, eff_oy) = if pad > 0.0 {
        let pad_u = pad as u32;
        let mut padded = FloatBuf::clear(work.w + pad_u * 2, work.h + pad_u * 2);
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
        (frame_ox - pad, frame_oy - pad)
    } else {
        (frame_ox, frame_oy)
    };
    // Match Color/Light sample their reference at render time (needs the
    // stack + assets); without a stack the baked zeros grade to identity.
    let match_resolved =
        stack.and_then(|st| super::effects::resolve_match_stats(layer, &layer.effects, st, assets));
    let effects: &[EvaluatedEffect] = match match_resolved.as_ref() {
        Some(v) => v,
        None => &layer.effects,
    };
    // Exotic blend modes composite the aura through their own math — the
    // GPU aura (which rides the content pipework) stays Normal-only.
    let aura_handled = apply_layer_fx(
        &mut work,
        base_w,
        base_h,
        effects,
        &fx,
        true,
        layer.blend_mode == BlendMode::Normal,
    );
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
        // Blur runs in work-buffer (local px) space, before the world map,
        // so the radius applies unscaled — it is a content-space value.
        blur_buffer(&mut work, blur_total);
    }
    if let Some((intensity, radius)) = bloom {
        if !super::buffer::bloom_buffer(&mut work, intensity, radius) {
            apply_bloom(&mut work, intensity, radius);
        }
    }
    // World map (frame px -> output px of this AABB box). Buffer (0, 0) is
    // local `frame origin`, so the translation carries `W * origin`.
    let mut pmap = Proj::translation(-bbox.min.x * kx, -bbox.min.y * ky)
        .mul(Proj::scale(kx, ky))
        .mul(comp_map)
        .mul(Proj::translation(eff_ox, eff_oy));
    // Perspective skew folds into the map (same as the full-comp path:
    // the skew runs first in local px, the world map scales after it).
    for eff in &layer.effects {
        if !eff.enabled {
            continue;
        }
        if let EvaluatedEffectType::Perspective { skew_x, skew_y } = &eff.effect_type {
            if skew_x.abs() >= 0.05 || skew_y.abs() >= 0.05 {
                // Skew runs in work-buffer coords, where padding shifts
                // the content center by `pad`.
                pmap = pmap.mul(Proj::from_aff(skew_about(
                    *skew_x,
                    *skew_y,
                    base_w / 2.0 + pad,
                    base_h / 2.0 + pad,
                )));
            }
            break;
        }
    }
    let mut shifted = pmap;
    // Transform stock plug-in folds into the map (translate in output px,
    // scale/rotate about the AABB center).
    for eff in &layer.effects {
        if !eff.enabled {
            continue;
        }
        if let EvaluatedEffectType::Stock { plugin, params, .. } = &eff.effect_type {
            if *plugin == StockPlugin::TransformFx {
                use compositor::fx::stock_p;
                shifted = fold_transform_proj(
                    shifted,
                    ow as f32 * 0.5,
                    oh as f32 * 0.5,
                    stock_p(*plugin, params, 0) * kx,
                    stock_p(*plugin, params, 1) * ky,
                    stock_p(*plugin, params, 2),
                    stock_p(*plugin, params, 3),
                );
            }
        }
    }
    // Drop shadow (softness blurs the silhouette once, up front). The
    // GPU aura chain may have served it already — skip to avoid double-
    // applying (and skip the rest of the stack, else CPU-only layers
    // would still pay the sil extraction).
    let mut shadow = None;
    let mut shadow_blurred: Option<FloatBuf> = None;
    if !aura_handled {
        for eff in &layer.effects {
            if !eff.enabled {
                continue;
            }
            if let EvaluatedEffectType::DropShadow {
                distance,
                angle,
                softness,
                opacity,
                color,
            } = &eff.effect_type
            {
                let rad = angle.to_radians();
                shadow = Some((
                    distance * rad.cos() * kx,
                    distance * rad.sin() * ky,
                    (opacity / 100.0).clamp(0.0, 1.0) * 0.75,
                    *color,
                ));
                if *softness > 0.5 {
                    // Alpha-only silhouette, blurred in work px.
                    let mut sil = FloatBuf::clear(work.w, work.h);
                    for (d, s) in sil.px.iter_mut().zip(work.px.iter()) {
                        *d = Px {
                            r: 0.0,
                            g: 0.0,
                            b: 0.0,
                            a: s.a,
                        };
                    }
                    blur_buffer(&mut sil, *softness);
                    shadow_blurred = Some(sil);
                }
                break;
            }
        }
    }
    // Outer glow (blurred expanded silhouette rendered outward).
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
                let glow_radius = (size * kx).clamp(0.5, 2048.0);
                let glow_opacity = (opacity / 100.0).clamp(0.0, 1.0);
                if glow_opacity > 0.01 && glow_radius > 0.5 {
                    // Build alpha silhouette with optional spread dilation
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
                    blur_buffer(&mut sil, glow_radius);
                    let glow_params = Some((0.0, 0.0, glow_opacity, *color));
                    // Blit glow underneath onto out buffer
                    blit_projective(
                        &mut out,
                        &work,
                        shifted,
                        layer.effective_opacity.clamp(0.0, 1.0),
                        BlendMode::Normal,
                        glow_params,
                        Some(&sil),
                    );
                }
                break;
            }
        }
    }
    let normal = layer.blend_mode == BlendMode::Normal;
    if normal {
        blit_projective(
            &mut out,
            &work,
            shifted,
            layer.effective_opacity.clamp(0.0, 1.0),
            BlendMode::Normal,
            shadow,
            shadow_blurred.as_ref(),
        );
    } else {
        // Exotic modes blend against the sampled backdrop average (the
        // viewport stacks isolated per-layer divs, so there is no live
        // per-pixel backdrop here — the export path in comp.rs does the
        // exact per-pixel composite). Blit ISOLATED first (transparent
        // backdrop), then blend each covered pixel once vs the backdrop:
        // pre-compositing over the backdrop and blending again would feed
        // `blend(backdrop, src_over_backdrop)` instead of
        // `blend(backdrop, src)` and wash every exotic mode out.
        // Uncovered pixels stay transparent so the real layers below show
        // through the div stack (blending transparent src is identity).
        let mut tmp = FloatBuf::clear(ow, oh);
        blit_projective(
            &mut tmp,
            &work,
            shifted,
            layer.effective_opacity.clamp(0.0, 1.0),
            BlendMode::Normal,
            shadow,
            shadow_blurred.as_ref(),
        );
        let mut bg = FloatBuf::clear(ow, oh);
        for (i, s) in tmp.px.iter().enumerate() {
            if s.a <= 0.003 {
                continue;
            }
            // Backdrop blend is positional (dissolve dither stability).
            let x = (i as u32 % bg.w) as i32;
            let y = (i as u32 / bg.w) as i32;
            let mut d = if let Some(bb) = backdrop_buf {
                bb.get(x, y)
            } else {
                Px::from_color(backdrop)
            };
            d.blend_over_at(*s, layer.blend_mode, x, y);
            bg.px[i] = d;
        }
        out = bg;
    }
    let avg = out.average();
    let empty = avg.a < 0.004;
    (out, avg, empty)
}

/// Blit `src` into `dst` through an affine local->dst map with bilinear
/// sampling, opacity, and blend mode. `shadow` draws a blurred offset
/// silhouette underneath first (drop shadow); `shadow_src` optionally
/// overrides the silhouette shape (pre-softened alpha buffer).
pub fn blit_affine(
    dst: &mut FloatBuf,
    src: &FloatBuf,
    map: Aff,
    opacity: f32,
    blend: BlendMode,
    shadow: Option<(f32, f32, f32, Color)>,
    shadow_src: Option<&FloatBuf>,
) {
    if let Some(inv) = aff_invert(map) {
        blit_sampled(
            dst,
            src,
            |x, y| Some(aff_apply(inv, x, y)),
            opacity,
            blend,
            shadow,
            shadow_src,
        );
    }
}

/// Like `blit_affine`, through a full projective (homography) map.
pub fn blit_projective(
    dst: &mut FloatBuf,
    src: &FloatBuf,
    map: Proj,
    opacity: f32,
    blend: BlendMode,
    shadow: Option<(f32, f32, f32, Color)>,
    shadow_src: Option<&FloatBuf>,
) {
    if let Some(inv) = map.inverse() {
        blit_sampled(
            dst,
            src,
            |x, y| inv.apply(x, y),
            opacity,
            blend,
            shadow,
            shadow_src,
        );
    }
}

fn blit_sampled(
    dst: &mut FloatBuf,
    src: &FloatBuf,
    sample: impl Fn(f32, f32) -> Option<(f32, f32)>,
    opacity: f32,
    blend: BlendMode,
    shadow: Option<(f32, f32, f32, Color)>,
    shadow_src: Option<&FloatBuf>,
) {
    let op = opacity.clamp(0.0, 1.0);
    // Drop shadow silhouettes first.
    if let Some((sh_dx, sh_dy, sh_alpha, sh_color)) = shadow {
        if sh_alpha > 0.01 {
            // Softened silhouette when provided, else the sharp source.
            let sil = shadow_src.unwrap_or(src);
            // The silhouette buffer lives in work px; map it through the
            // same transform by scaling sample coords into its space.
            let sx = sil.w as f32 / src.w.max(1) as f32;
            let sy = sil.h as f32 / src.h.max(1) as f32;
            for y in 0..dst.h {
                for x in 0..dst.w {
                    let Some((u, v)) = sample(x as f32 - sh_dx, y as f32 - sh_dy) else {
                        continue;
                    };
                    let s = sil.sample(u * sx, v * sy);
                    if s.a > 0.01 {
                        let a = (s.a * sh_alpha * op).clamp(0.0, 1.0);
                        let p = Px {
                            r: sh_color.r * a,
                            g: sh_color.g * a,
                            b: sh_color.b * a,
                            a,
                        };
                        let dstp = dst.get(x as i32, y as i32);
                        let mut out = dstp;
                        out.blend_over(p, BlendMode::Normal);
                        dst.put(x as i32, y as i32, out);
                    }
                }
            }
        }
    }
    for y in 0..dst.h {
        for x in 0..dst.w {
            let Some((u, v)) = sample(x as f32, y as f32) else {
                continue;
            };
            let mut s = src.sample(u, v);
            if s.a <= 0.003 {
                continue;
            }
            s.scale(op);
            let dstp = dst.get(x as i32, y as i32);
            let mut out = dstp;
            // Dissolve dithers inside (spatially stable speckle).
            out.blend_over_at(s, blend, x as i32, y as i32);
            dst.put(x as i32, y as i32, out);
        }
    }
}

/// Projective map from this layer's local coordinates to composition space
/// (origin at comp center). Flat layers with the default camera use the 2D
/// world affine; 3D layers / non-default cameras use the camera projection.
pub fn layer_comp_map(layer: &EvaluatedLayer, camera: &project::Camera3d) -> Option<Proj> {
    if !layer.transform.is_3d() && camera.is_default() {
        let wm = layer.world_matrix();
        return Some(Proj::from_aff(Aff {
            a: wm.a,
            b: wm.b,
            c: wm.c,
            d: wm.d,
            tx: wm.tx,
            ty: wm.ty,
        }));
    }
    let world3 = compositor::AffineTransform3D::layer_world_3d(&layer.transform);
    world3
        .plane_homography(camera)
        .and_then(Proj::from_homography)
}

/// Bounds of a layer-local box projected through `map`; None when a corner
/// sits behind the camera.
pub fn projected_bbox(map: &Proj, local_box: &BoundingBox2D) -> Option<BoundingBox2D> {
    let m = map.m;
    let mut pts = [Vec2::ZERO; 4];
    for (dst, corner) in pts.iter_mut().zip(local_box.corners()) {
        let (x, y) = (corner.x, corner.y);
        let w = m[2][0] * x + m[2][1] * y + m[2][2];
        if w <= 1e-6 {
            return None;
        }
        *dst = Vec2::new(
            (m[0][0] * x + m[0][1] * y + m[0][2]) / w,
            (m[1][0] * x + m[1][1] * y + m[1][2]) / w,
        );
    }
    BoundingBox2D::from_points(pts)
}

/// Base content dims (mirror the viewer estimate for pivot consistency).
/// Raster frame for a pen/path shape layer: `(origin, w, h)` in layer-local
/// coords. The content buffer spans `origin .. origin + (w, h)` (tight path
/// bounds plus pad); drawing subtracts `origin` and world boxes are built
/// from this frame. Non-path layers use `(ZERO, base_w, base_h)`.
pub fn path_frame(path_data: &str) -> (Vec2, f32, f32) {
    path_frame_padded(path_data, 0.0)
}

/// Pen-path content frame with extra pad (outer strokes reach past the
/// fixed 8px pad). All box/dims/origin callers must use the same extra
/// (see `shape_outer_pad`) so mapping stays exact.
pub fn path_frame_padded(path_data: &str, extra: f32) -> (Vec2, f32, f32) {
    match project::Path::from_svg(path_data).frame(8.0 + extra.max(0.0)) {
        Some((origin, size)) => (origin, size.x, size.y),
        None => (Vec2::ZERO, 400.0, 300.0),
    }
}

/// Apply vector path effects (trim/sine) to an already-parsed path.
/// Runs at raster time: trim changes topology per frame, so it can never
/// be a keyframed `Property<Path>`.
/// True when an enabled Trim Path effect is present.
fn has_trim_path(effects: &[EvaluatedEffect]) -> bool {
    effects
        .iter()
        .any(|eff| eff.enabled && matches!(eff.effect_type, EvaluatedEffectType::TrimPath { .. }))
}

/// Extra frame pad for outer strokes (the fixed 8px path pad covers
/// centered/inner nibs up to 8px; outer strokes live fully outside).
pub fn shape_outer_pad(source: &LayerSource) -> f32 {
    match source {
        LayerSource::Shape {
            shape_type:
                ShapeType::Rectangle {
                    stroke_width,
                    stroke_position,
                    ..
                }
                | ShapeType::Ellipse {
                    stroke_width,
                    stroke_position,
                    ..
                }
                | ShapeType::Path {
                    stroke_width,
                    stroke_position,
                    ..
                },
        } => StrokePosition::from_str(stroke_position).pad(stroke_width.value),
        _ => 0.0,
    }
}

/// Trim-only subset of [`apply_path_fx`] for Rectangle/Ellipse shapes:
/// trim windows never expand bounds, so the fixed content box stays valid.
/// (SinePath can push outlines past the box — Path shapes only.)
fn apply_trim_only(path: &project::Path, effects: &[EvaluatedEffect]) -> project::Path {
    let mut out = path.clone();
    for eff in effects {
        if !eff.enabled {
            continue;
        }
        if let EvaluatedEffectType::TrimPath { start, end, offset } = &eff.effect_type {
            out = apply_trim_path(&out, *start, *end, *offset);
        }
    }
    out
}

fn apply_path_fx(path: &project::Path, effects: &[EvaluatedEffect]) -> project::Path {
    let mut out = path.clone();
    for eff in effects {
        if !eff.enabled {
            continue;
        }
        match &eff.effect_type {
            EvaluatedEffectType::TrimPath { start, end, offset } => {
                out = apply_trim_path(&out, *start, *end, *offset);
            }
            EvaluatedEffectType::SinePath {
                amplitude,
                frequency,
                phase,
            } => {
                out = out.sine_displace(*amplitude, *frequency, *phase);
            }
            _ => {}
        }
    }
    out
}

/// Trim window with offset. Closed paths rotate the window around
/// (After Effects behavior, concatenated over the wrap joint); open
/// paths clamp.
fn apply_trim_path(path: &project::Path, start: f32, end: f32, offset: f32) -> project::Path {
    let shift = offset / 100.0;
    if path.closed && shift.abs() > 1e-6 {
        let a = (start / 100.0 + shift).rem_euclid(1.0);
        let b = (end / 100.0 + shift).rem_euclid(1.0);
        if a <= b {
            return path.trim(a, b, 0.5);
        }
        let p1 = path.trim(a, 1.0, 0.5);
        let p2 = path.trim(0.0, b, 0.5);
        let mut pts = p1.points;
        let mut tail = p2.points.into_iter();
        let _ = tail.next(); // == p1 end (t=1 identifies with t=0)
        pts.extend(tail);
        return project::Path {
            points: pts,
            closed: false,
        };
    }
    path.trim(start / 100.0, end / 100.0, 0.5)
}

/// Resolve the instancing guide path: own shape outline first, then the
/// text path, else a straight baseline across the content box. Shape
/// primitives convert to their outline paths; coordinates are layer-local,
/// matching the motif raster frame below.
fn instance_guide(layer: &EvaluatedLayer, base_w: f32, base_h: f32) -> Option<project::Path> {
    match &layer.source {
        LayerSource::Shape { shape_type } => match shape_type {
            ShapeType::Path { path_data, .. } => Some(project::Path::from_svg(path_data)),
            ShapeType::Rectangle { width, height, .. } => Some(project::Path::rectangle(
                0.0,
                0.0,
                width.value.max(1.0),
                height.value.max(1.0),
            )),
            ShapeType::Ellipse {
                radius_x, radius_y, ..
            } => {
                let (rx, ry) = (radius_x.value.max(1.0), radius_y.value.max(1.0));
                Some(project::Path::ellipse(rx, ry, rx, ry))
            }
        },
        LayerSource::Text {
            text_path: Some(p), ..
        } => Some(p.clone()),
        _ => None,
    }
    .filter(|p| p.points.len() >= 2)
    .or_else(|| {
        // Straight horizontal baseline through the middle.
        let w = base_w.max(8.0);
        let h = base_h.max(8.0);
        Some(project::Path {
            points: vec![
                project::PathPoint::corner(Vec2::new(0.0, h * 0.5)),
                project::PathPoint::corner(Vec2::new(w, h * 0.5)),
            ],
            closed: false,
        })
    })
}

/// Stamp the layer's own raster (minus instance effects) along the guide
/// path: `count` stamps spread over `spread`% starting at `offset`%,
/// rotated toward the tangent by `follow`%, scaled by `scale`%.
struct RasterInstancedArgs<'a> {
    layer: &'a EvaluatedLayer,
    count: f32,
    spread: f32,
    offset: f32,
    follow: f32,
    scale: f32,
    base_w: f32,
    base_h: f32,
}

fn raster_instanced(args: RasterInstancedArgs<'_>) -> Option<FloatBuf> {
    let RasterInstancedArgs {
        layer,
        count,
        spread,
        offset,
        follow,
        scale,
        base_w,
        base_h,
    } = args;
    let guide = instance_guide(layer, base_w, base_h)?;
    let mut motif_layer = layer.clone();
    motif_layer.effects.retain(|e| {
        !(e.enabled && matches!(e.effect_type, EvaluatedEffectType::InstancePath { .. }))
    });
    let motif = raster_content(&motif_layer, base_w, base_h)?;
    if motif.w == 0 || motif.h == 0 {
        return None;
    }
    let mut out = FloatBuf::clear(motif.w, motif.h);
    let n = count.round().clamp(1.0, 32.0) as usize;
    let denom = (n - 1).max(1) as f32;
    let (cxm, cym) = (motif.w as f32 * 0.5, motif.h as f32 * 0.5);
    let s = (scale / 100.0).clamp(0.01, 4.0);
    let fa = (follow / 100.0).clamp(0.0, 1.0);
    for i in 0..n {
        let mut t = offset / 100.0 + spread / 100.0 * (i as f32 / denom);
        t = if guide.closed {
            t.rem_euclid(1.0)
        } else {
            t.clamp(0.0, 1.0)
        };
        let pos = guide.point_at_ratio(t, 0.5)?;
        let ang = guide.tangent_at_ratio(t, 0.5).unwrap_or(0.0) * fa;
        let rad = ang.to_radians();
        let (co, si) = (rad.cos(), rad.sin());
        // T(pos) * R(ang) * S(s) * T(-center).
        let map = aff_mul(
            Aff {
                a: 1.0,
                b: 0.0,
                c: 0.0,
                d: 1.0,
                tx: pos.x,
                ty: pos.y,
            },
            aff_mul(
                Aff {
                    a: co,
                    b: si,
                    c: -si,
                    d: co,
                    tx: 0.0,
                    ty: 0.0,
                },
                Aff {
                    a: s,
                    b: 0.0,
                    c: 0.0,
                    d: s,
                    tx: -cxm * s,
                    ty: -cym * s,
                },
            ),
        );
        blit_affine(&mut out, &motif, map, 1.0, BlendMode::Normal, None, None);
    }
    Some(out)
}

/// Local content box for a layer: path shapes use their raster frame,
/// everything else spans `(0, 0, base_w, base_h)`. Shared by the rasterizer,
/// the viewer shells and the transform gizmo so pixels, hit areas and
/// handles always agree (pen paths live in arbitrary local coords).
pub fn layer_local_box(layer: &EvaluatedLayer, base_w: f32, base_h: f32) -> BoundingBox2D {
    match &layer.source {
        LayerSource::Shape {
            shape_type: ShapeType::Path { path_data, .. },
        } => {
            let (origin, w, h) = path_frame_padded(path_data, shape_outer_pad(&layer.source));
            BoundingBox2D::from_origin_size(origin, Vec2::new(w, h))
        }
        _ => BoundingBox2D::from_origin_size(Vec2::ZERO, Vec2::new(base_w, base_h)),
    }
}

/// Content origin in layer-local px: pin rests and kernel sample points
/// are relative to it. Equals `layer_local_box().min` without needing
/// content dims (only pen paths move the origin).
pub fn layer_content_origin(source: &LayerSource) -> Vec2 {
    match source {
        LayerSource::Shape {
            shape_type: ShapeType::Path { path_data, .. },
        } => path_frame_padded(path_data, shape_outer_pad(source)).0,
        _ => Vec2::ZERO,
    }
}

/// Maximum outward visual expansion (padding in local pixels) needed by active
/// layer effects (Outer Glow, Drop Shadow, Gaussian Blur, Bloom, Glare/Glow plugins,
/// plus every geometric effect that pushes pixels out of the content box:
/// Perspective, Displacement, Warp, TransformFx).
pub fn layer_effect_padding(layer: &EvaluatedLayer, base_w: f32, base_h: f32) -> f32 {
    let mut pad = 0.0f32;
    for eff in &layer.effects {
        if !eff.enabled {
            continue;
        }
        match &eff.effect_type {
            EvaluatedEffectType::GaussianBlur { radius } => {
                pad = pad.max(*radius * 2.5);
            }
            EvaluatedEffectType::Bloom { intensity, radius } if *intensity > 0.1 => {
                pad = pad.max(*radius * 2.0);
            }
            EvaluatedEffectType::OuterGlow {
                size,
                spread,
                opacity,
                ..
            } if *opacity > 0.5 => {
                pad = pad.max(*size * 2.0 + *spread * 2.5);
            }
            EvaluatedEffectType::DropShadow {
                distance,
                softness,
                opacity,
                ..
            } if *opacity > 0.5 => {
                pad = pad.max(distance.abs() + *softness * 2.5);
            }
            // Geometric effects remap pixels outside the content box
            // (same math as their kernels: skew_about tan clamps, (lum-0.5)
            // displacement range, warp amplitude). Without this the skewed
            // corners are cut by the fixed-size blit destination.
            EvaluatedEffectType::Perspective { skew_x, skew_y } => {
                let sx = skew_x.to_radians().tan().clamp(-2.0, 2.0).abs();
                let sy = skew_y.to_radians().tan().clamp(-2.0, 2.0).abs();
                pad = pad.max(sx * base_h / 2.0).max(sy * base_w / 2.0);
            }
            EvaluatedEffectType::DisplacementMap {
                max_horizontal,
                max_vertical,
                ..
            } => {
                pad = pad
                    .max(max_horizontal.abs() / 2.0)
                    .max(max_vertical.abs() / 2.0);
            }
            EvaluatedEffectType::Warp { amount, pins, .. } => {
                pad = pad.max(amount.abs() / 100.0 * base_w.min(base_h) * 0.25);
                pad = pad.max(project::warp::max_offset(pins));
            }
            EvaluatedEffectType::Puppet { pins, .. } => {
                pad = pad.max(project::puppet::max_offset(pins));
            }
            EvaluatedEffectType::TextOutline { width, offset, .. } => {
                // Outline band reach (same extents as the text rasterizer:
                // width plus offset either way); without this wide outlines
                // are cut by the fixed-size blit destination.
                pad = pad.max(width.max(0.0) + offset.abs());
            }
            EvaluatedEffectType::SinePath { amplitude, .. } => {
                pad = pad.max(amplitude.abs());
            }
            EvaluatedEffectType::InstancePath { scale, .. } => {
                // Stamps travel the whole guide path at up to 2x motif
                // size; half the diagonal covers the overhang.
                pad = pad.max((base_w.max(base_h)) * 0.5 * (scale / 100.0).clamp(0.1, 2.0));
            }
            EvaluatedEffectType::Stock { plugin, params, .. } => {
                use compositor::fx::stock_p;
                match *plugin {
                    StockPlugin::Glow => {
                        let radius = stock_p(*plugin, params, 1);
                        pad = pad.max(radius * 2.0);
                    }
                    StockPlugin::Glare => {
                        let len = stock_p(*plugin, params, 1);
                        pad = pad.max(len * 1.5);
                    }
                    StockPlugin::LongShadow => {
                        pad = pad.max(stock_p(*plugin, params, 1).clamp(0.0, 1024.0));
                    }
                    StockPlugin::Saber => {
                        pad = pad.max(stock_p(*plugin, params, 1).clamp(0.0, 200.0));
                    }
                    StockPlugin::LightRays => {
                        pad = pad.max(stock_p(*plugin, params, 1).clamp(0.0, 200.0));
                    }
                    StockPlugin::TransformFx => {
                        let tx = stock_p(*plugin, params, 0).abs();
                        let ty = stock_p(*plugin, params, 1).abs();
                        let s = (stock_p(*plugin, params, 2) / 100.0).max(0.0);
                        let r = stock_p(*plugin, params, 3).to_radians();
                        let (sn, cs) = (r.sin().abs(), r.cos().abs());
                        let hw = (base_w * cs + base_h * sn) / 2.0 * s;
                        let hh = (base_w * sn + base_h * cs) / 2.0 * s;
                        pad = pad
                            .max(tx)
                            .max(ty)
                            .max(hw - base_w / 2.0)
                            .max(hh - base_h / 2.0);
                    }
                    _ => {}
                }
            }
            EvaluatedEffectType::NodeGraph {} => {
                if let Some(graph) = &eff.graph {
                    pad = pad.max(project::modifier::graph_padding(graph, base_w, base_h));
                }
            }
            _ => {}
        }
    }
    // Native text stroke reaches beyond glyph ink by its width.
    if let LayerSource::Text { stroke_width, .. } = &layer.source {
        pad = pad.max(stroke_width.value.max(0.0));
    }
    pad.ceil().min(1024.0)
}

/// The local bounding box expanded by effect visual padding.
pub fn layer_render_box(layer: &EvaluatedLayer, base_w: f32, base_h: f32) -> BoundingBox2D {
    let local_box = layer_local_box(layer, base_w, base_h);
    let pad = layer_effect_padding(layer, base_w, base_h);
    if pad <= 0.0 {
        local_box
    } else {
        BoundingBox2D::new(
            Vec2::new(local_box.min.x - pad, local_box.min.y - pad),
            Vec2::new(local_box.max.x + pad, local_box.max.y + pad),
        )
    }
}

/// Gizmo corner handles in layer-local coords: the corners of the
/// origin-aware content box (pen paths live at the frame origin, not
/// `(0, 0)`). The viewer maps these through the world matrix, so handles
/// sit on the shell box for every layer kind.
pub fn gizmo_local_corners(layer: &EvaluatedLayer, base_w: f32, base_h: f32) -> [Vec2; 4] {
    let b = layer_render_box(layer, base_w, base_h);
    [
        Vec2::new(b.min.x, b.min.y),
        Vec2::new(b.max.x, b.min.y),
        Vec2::new(b.max.x, b.max.y),
        Vec2::new(b.min.x, b.max.y),
    ]
}

pub fn layer_base_dims(
    layer: &EvaluatedLayer,
    comp_w: f32,
    comp_h: f32,
    assets: &HashMap<String, Arc<RgbaImage>>,
) -> (f32, f32) {
    match &layer.source {
        LayerSource::Solid { width, height, .. } => (*width as f32, *height as f32),
        LayerSource::Image { asset_id } => {
            // Prefer the evaluated content size when known, else asset dims.
            if let Some(img) = assets.get(asset_id) {
                (img.width() as f32, img.height() as f32)
            } else {
                (1920.0, 1080.0)
            }
        }
        LayerSource::Video { asset_id, .. } => {
            // Prefer the decoded frame's size; fall back before first decode.
            if let Some(img) = assets.get(asset_id) {
                (img.width() as f32, img.height() as f32)
            } else {
                (1920.0, 1080.0)
            }
        }
        LayerSource::Text {
            text,
            font_size,
            text_path,
            stroke_width,
            ..
        } => {
            // Stroke reach (native width, or outline override width+offset)
            // so wide outlines fit the estimate box instead of clipping.
            let mut sw = stroke_width.value.max(0.0);
            for eff in &layer.effects {
                if !eff.enabled {
                    continue;
                }
                if let EvaluatedEffectType::TextOutline { width, offset, .. } = &eff.effect_type {
                    sw = width.max(0.0) + offset.abs();
                    break;
                }
            }
            if let Some(path) = text_path {
                // Size origin-inclusive so the path-placed glyphs (which
                // span from the local origin) are not clipped.
                if let Some((mn, mx)) = path.bounds() {
                    let pad = font_size.value * 1.5 + 16.0 + sw;
                    let x0 = mn.x.min(0.0) - pad;
                    let y0 = mn.y.min(0.0) - pad;
                    let x1 = mx.x.max(0.0) + pad;
                    let y1 = mx.y.max(0.0) + pad;
                    return ((x1 - x0).max(64.0), (y1 - y0).max(64.0));
                }
            }
            let len = text.value.chars().count().max(1) as f32;
            let fs = font_size.value;
            (
                (len * fs * 0.6 + 40.0 + sw * 2.0).max(100.0),
                (fs * 1.4 + 20.0 + sw * 2.0).max(40.0),
            )
        }
        LayerSource::Shape { shape_type } => match shape_type {
            ShapeType::Rectangle {
                width,
                height,
                stroke_width,
                stroke_position,
                ..
            } => {
                // Outer strokes live outside the edge: grow the box so the
                // outline is never clipped (raster_content draws shifted).
                let pad = StrokePosition::from_str(stroke_position).pad(stroke_width.value);
                (width.value + 2.0 * pad, height.value + 2.0 * pad)
            }
            ShapeType::Ellipse {
                radius_x,
                radius_y,
                stroke_width,
                stroke_position,
                ..
            } => {
                let pad = StrokePosition::from_str(stroke_position).pad(stroke_width.value);
                (
                    radius_x.value * 2.0 + 2.0 * pad,
                    radius_y.value * 2.0 + 2.0 * pad,
                )
            }
            ShapeType::Path { path_data, .. } => {
                // Frame-aware bounds (see `path_frame`): pen paths live in
                // arbitrary local coords, not inside (0, 0, size). Outer
                // strokes grow the frame (same pad as the rasterizer).
                let (_, w, h) = path_frame_padded(path_data, shape_outer_pad(&layer.source));
                (w, h)
            }
        },
        _ => (comp_w, comp_h),
    }
}

pub fn raster_layer_content(
    layer: &EvaluatedLayer,
    base_w: f32,
    base_h: f32,
    assets: &HashMap<String, Arc<RgbaImage>>,
) -> Option<FloatBuf> {
    match &layer.source {
        LayerSource::Image { asset_id } | LayerSource::Video { asset_id, .. } => {
            // Decoded by the caller into `assets` keyed by asset id.
            if let Some(img) = assets.get(asset_id) {
                let (w, h) = (img.width(), img.height());
                let mut buf = FloatBuf::clear(w.max(1), h.max(1));
                for y in 0..h {
                    for x in 0..w {
                        let p = img.get_pixel(x, y);
                        buf.px[(y * w + x) as usize] = Px {
                            r: p[0] as f32 / 255.0,
                            g: p[1] as f32 / 255.0,
                            b: p[2] as f32 / 255.0,
                            a: p[3] as f32 / 255.0,
                        };
                    }
                }
                Some(buf)
            } else {
                raster_content(layer, base_w, base_h)
            }
        }
        _ => raster_content(layer, base_w, base_h),
    }
}

pub(crate) fn apply_layer_fx(
    buf: &mut FloatBuf,
    base_w: f32,
    base_h: f32,
    effects: &[EvaluatedEffect],
    fx: &RasterFx,
    allow_gpu: bool,
    aura_ok: bool,
) -> bool {
    // Whole-chain GPU fast path (viewport only; export stays CPU-exact):
    // deterministic stock twins run natively, everything else (or any GPU
    // miss) falls through to the per-pixel CPU chain below.
    if allow_gpu {
        let (ran, handled) = super::buffer::gpu_fx_chain(buf, effects, fx.time_s, aura_ok);
        if ran {
            return handled;
        }
    }
    for eff in effects {
        if !eff.enabled {
            continue;
        }
        if let EvaluatedEffectType::NodeGraph {} = &eff.effect_type {
            super::effects::apply_graph_effect_pixels(buf, eff);
            continue;
        }
        match &eff.effect_type {
            EvaluatedEffectType::GaussianBlur { .. }
            | EvaluatedEffectType::DropShadow { .. }
            | EvaluatedEffectType::OuterGlow { .. }
            | EvaluatedEffectType::Bloom { .. }
            | EvaluatedEffectType::Perspective { .. }
            | EvaluatedEffectType::TextOutline { .. }
            | EvaluatedEffectType::TextBevel { .. }
            | EvaluatedEffectType::TrimPath { .. }
            | EvaluatedEffectType::SinePath { .. }
            | EvaluatedEffectType::InstancePath { .. } => {
                // Handled at raster/blur/blit stages.
            }
            other => apply_effect_pixels(buf, base_w, base_h, other, fx),
        }
    }
    false
}

pub(crate) fn apply_bloom(buf: &mut FloatBuf, intensity: f32, radius_px: f32) {
    let k = (intensity / 100.0).clamp(0.0, 1.0);
    if k <= 0.0 {
        return;
    }
    // Bright-pass copy.
    let mut bright = FloatBuf::clear(buf.w, buf.h);
    for (i, p) in buf.px.iter().enumerate() {
        let lum = 0.299 * p.r + 0.587 * p.g + 0.114 * p.b;
        if lum > 0.45 {
            bright.px[i] = *p;
        }
    }
    blur_buffer(&mut bright, radius_px.max(1.0));
    // Screen the glow back (straight-space math, premultiplied store).
    for (d, g) in buf.px.iter_mut().zip(bright.px.iter()) {
        if g.a <= 0.0 || d.a <= 0.0 {
            continue;
        }
        let (dr, dg, db) = (d.r / d.a, d.g / d.a, d.b / d.a);
        let (gr, gg, gb) = (g.r / g.a, g.g / g.a, g.b / g.a);
        let s = |x: f32, y: f32| 1.0 - (1.0 - x) * (1.0 - y * k);
        d.r = s(dr, gr).clamp(0.0, 1.0) * d.a;
        d.g = s(dg, gg).clamp(0.0, 1.0) * d.a;
        d.b = s(db, gb).clamp(0.0, 1.0) * d.a;
    }
}

/// Adjustment layer: post-process the composite beneath it.
pub(crate) fn apply_adjustment(buf: &mut FloatBuf, effects: &[EvaluatedEffect], fx: &RasterFx) {
    let mut blur_total = 0.0f32;
    let mut sharpen: Option<(f32, f32)> = None;
    let mut vignette: Option<(f32, f32)> = None;
    for eff in effects {
        if !eff.enabled {
            continue;
        }
        match &eff.effect_type {
            EvaluatedEffectType::GaussianBlur { radius } => blur_total += *radius,
            EvaluatedEffectType::Sharpen { amount, radius } => {
                if *amount > 0.5 {
                    sharpen = Some((*amount, *radius));
                }
            }
            EvaluatedEffectType::Vignette { amount, softness } if *amount > 0.05 => {
                vignette = Some((*amount, *softness));
            }
            _ => {}
        }
    }
    if blur_total > 0.25 {
        blur_buffer(buf, blur_total);
    }
    if let Some((amount, radius)) = sharpen {
        apply_sharpen(buf, amount, radius);
    }
    if let Some((amount, softness)) = vignette {
        apply_vignette(buf, amount, softness);
    }
    // Spatial stock plug-ins resolve at buffer level; per-pixel stock
    // resolves through process_color in the loop below.
    for eff in effects {
        if !eff.enabled {
            continue;
        }
        if let EvaluatedEffectType::Stock {
            plugin,
            params,
            colors,
        } = &eff.effect_type
        {
            if plugin.descriptor().spatial {
                apply_stock(buf, *plugin, params, colors, fx);
            }
        }
    }
    for eff in effects {
        if !eff.enabled {
            continue;
        }
        if let EvaluatedEffectType::NodeGraph {} = &eff.effect_type {
            super::effects::apply_graph_effect_pixels(buf, eff);
            continue;
        }
        match &eff.effect_type {
            EvaluatedEffectType::GaussianBlur { .. } => {}
            other => {
                for p in buf.px.iter_mut() {
                    if p.a <= 0.0 {
                        continue;
                    }
                    let c = other.process_color(p.to_color());
                    // Keyed alpha applies (premultiplied store).
                    *p = Px::from_color(c);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use compositor::{LayerStackEvaluator, SceneGraph};
    use project::{Composition, Project, TimeCode};

    fn solid_layer() -> (Project, String) {
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let layer = project::Layer::solid("l1", "L", Color::WHITE, 100, 100, tc, tc);
        comp.add_layer(layer).unwrap();
        project.add_composition(comp).unwrap();
        (project, "c".to_string())
    }

    fn eval_first(project: &Project, comp_id: &str) -> compositor::EvaluatedLayer {
        let graph = SceneGraph::from_project(project, comp_id).expect("graph");
        let evaluator = LayerStackEvaluator::new();
        let stack = evaluator.evaluate(&graph, &TimeCode::from_frames(0, 30.0));
        stack.get_layer("l1").expect("layer").clone()
    }

    #[test]
    fn fingerprint_stable_and_sensitive() {
        let (project, comp_id) = solid_layer();
        let layer = eval_first(&project, &comp_id);
        let k1 = layer_cache_key(&layer, 0, 100, 100, false, 0);
        // Same inputs -> same key (cache hit, no Debug formatting).
        assert_eq!(k1, layer_cache_key(&layer, 0, 100, 100, false, 0));
        // Static layers ignore the frame (cross-frame hits during playback).
        assert_eq!(k1, layer_cache_key(&layer, 99, 100, 100, false, 0));
        // Quality flag participates.
        assert_ne!(k1, layer_cache_key(&layer, 0, 100, 100, true, 0));
        // Size participates.
        assert_ne!(k1, layer_cache_key(&layer, 0, 50, 50, false, 0));
        // Pure translation does NOT change the key: the raster is relative
        // to the box origin, so move-drags hit the cache and cost only a
        // relayout. Rotation changes the linear part, so it must miss.
        // (Evaluated through the real evaluator so world matrices match
        // production; mutating EvaluatedTransform fields by hand would not
        // refresh the stored world matrix.)
        let translated = {
            let mut project = Project::new("p", "P");
            let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
            let tc = TimeCode::from_frames(0, 30.0);
            let mut layer = project::Layer::solid("l1", "L", Color::WHITE, 100, 100, tc, tc);
            layer
                .transform
                .position
                .set_value(project::Vec2::new(111.0, -37.0));
            comp.add_layer(layer).unwrap();
            project.add_composition(comp).unwrap();
            eval_first(&project, "c")
        };
        assert_eq!(k1, layer_cache_key(&translated, 0, 100, 100, false, 0));
        let rotated = {
            let mut project = Project::new("p", "P");
            let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
            let tc = TimeCode::from_frames(0, 30.0);
            let mut layer = project::Layer::solid("l1", "L", Color::WHITE, 100, 100, tc, tc);
            layer.transform.rotation.set_value(23.0);
            comp.add_layer(layer).unwrap();
            project.add_composition(comp).unwrap();
            eval_first(&project, "c")
        };
        assert_ne!(k1, layer_cache_key(&rotated, 0, 100, 100, false, 0));
    }

    fn path_project() -> (Project, String) {
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        // Pen path in arbitrary local coords (negative + far from origin):
        // the old (0, 0, size) box clipped everything outside it.
        let layer = project::Layer::shape(
            "l1",
            "Pen",
            project::ShapeType::Path {
                path_data: "M -100.0 -50.0 L 100.0 60.0".to_string(),
                fill: project::Property::new("Fill", Color::WHITE),
                fill_gradient: None,
                stroke: project::Property::new("Stroke", Color::TRANSPARENT),
                stroke_width: project::Property::new("Stroke Width", 2.0),
                line_cap: "round".to_string(),
                line_join: "round".to_string(),
                stroke_position: "center".to_string(),
                dash: project::Property::new("Dash", 0.0),
                dash_gap: project::Property::new("Dash Gap", 0.0),
                dash_offset: project::Property::new("Dash Offset", 0.0),
                width_profile: Vec::new(),
            },
            tc,
            out,
        );
        comp.add_layer(layer).unwrap();
        project.add_composition(comp).unwrap();
        (project, "c".to_string())
    }

    #[test]
    fn gizmo_corners_use_frame_origin_for_paths() {
        // Pen path in negative coords: gizmo corners must sit on the frame
        // origin box (same box the shell and rasterizer use), not (0, 0).
        let (project, comp_id) = path_project();
        let layer = eval_first(&project, &comp_id);
        let (base_w, base_h) = (216.0, 126.0);
        let corners = gizmo_local_corners(&layer, base_w, base_h);
        let frame = layer_local_box(&layer, base_w, base_h);
        assert!(frame.min.x < 0.0 && frame.min.y < 0.0, "{frame:?}");
        assert_eq!(corners[0], frame.min);
        assert_eq!(corners[2], frame.max);
        // Solid layers keep the classic (0, 0, base) box.
        let (project, comp_id) = solid_layer();
        let layer = eval_first(&project, &comp_id);
        let corners = gizmo_local_corners(&layer, 100.0, 100.0);
        assert_eq!(corners[0], project::Vec2::new(0.0, 0.0));
        assert_eq!(corners[2], project::Vec2::new(100.0, 100.0));
    }

    #[test]
    fn path_frame_raster_covers_negative_coords() {
        use std::collections::HashMap;
        let (project, comp_id) = path_project();
        let layer = eval_first(&project, &comp_id);
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (base_w, base_h) = layer_base_dims(&layer, 1920.0, 1080.0, &assets);
        // Frame covers the whole stroke plus pad.
        assert!((base_w - 216.0).abs() < 1e-3, "{base_w}");
        assert!((base_h - 126.0).abs() < 1e-3, "{base_h}");
        // World box has real area (no collapse to a clipped sliver).
        let bbox = layer.local_to_world_bbox(&layer_local_box(&layer, base_w, base_h));
        assert!(bbox.width() > 200.0 && bbox.height() > 110.0, "{bbox:?}");
        // And the raster actually holds ink (not an empty/clipped buffer).
        let (buf, _avg, empty) = rasterize_layer(RasterizeLayerArgs {
            layer: &layer,
            base_w,
            base_h,
            out_w: base_w.ceil() as u32,
            out_h: base_h.ceil() as u32,
            comp_w: 1920.0,
            comp_h: 1080.0,
            backdrop: Color::BLACK,
            backdrop_buf: None,
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &assets,
            stack: None,
        });
        assert!(!empty, "negative-coord pen path must rasterize ink");
        assert!(buf.px.iter().any(|p| p.a > 0.05));
    }

    #[test]
    fn parented_shape_stays_rendered_with_blend() {
        use project::BlendMode;
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let bg = project::Layer::solid("bg", "BG", Color::WHITE, 1920, 1080, tc, out);
        comp.add_layer(bg).unwrap();
        let mut shape = project::Layer::shape(
            "l1",
            "Rect",
            project::ShapeType::Rectangle {
                width: project::Property::new("W", 200.0),
                height: project::Property::new("H", 100.0),
                corner_radius: project::Property::new("R", 0.0),
                fill: project::Property::new("Fill", Color::rgb(1.0, 0.0, 0.0)),
                fill_gradient: None,
                stroke: project::Property::new("Stroke", Color::TRANSPARENT),
                stroke_width: project::Property::new("Stroke Width", 0.0),
                size_linked: true,
                line_cap: "round".to_string(),
                line_join: "round".to_string(),
                stroke_position: "center".to_string(),
                dash: project::Property::new("Dash", 0.0),
                dash_gap: project::Property::new("Dash Gap", 0.0),
                dash_offset: project::Property::new("Dash Offset", 0.0),
                width_profile: Vec::new(),
            },
            tc,
            out,
        );
        shape.blend_mode = BlendMode::Multiply;
        shape.parent_id = Some("bg".to_string());
        comp.add_layer(shape).unwrap();
        project.add_composition(comp).unwrap();
        let graph = SceneGraph::from_project(&project, "c").expect("graph");
        let evaluator = LayerStackEvaluator::new();
        let stack = evaluator.evaluate(&graph, &TimeCode::from_frames(0, 30.0));
        let ids: Vec<&str> = stack
            .render_layers()
            .iter()
            .map(|l| l.id.as_str())
            .collect();
        assert!(
            ids.contains(&"l1"),
            "parented shape must stay rendered: {ids:?}"
        );
        // Multiply red over white is red (single blend application — the old
        // export path blended twice, vs transparent black first, and came
        // out black).
        let mut dst = crate::buffer::FloatBuf::clear(4, 4);
        for px in dst.px.iter_mut() {
            *px = crate::pixel::Px {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            };
        }
        let src = crate::pixel::Px {
            r: 1.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        };
        let mut d = dst.px[0];
        d.blend_over_at(src, BlendMode::Multiply, 0, 0);
        assert!((d.r - 1.0).abs() < 1e-4 && d.g.abs() < 1e-4 && d.b.abs() < 1e-4);
    }

    fn alpha_sum(buf: &FloatBuf) -> f32 {
        buf.px.iter().map(|p| p.a).sum()
    }

    fn path_layer_with_fx(fx: project::Effect) -> compositor::EvaluatedLayer {
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let mut layer = project::Layer::shape(
            "l1",
            "Pen",
            project::ShapeType::Path {
                path_data: "M 0 0 L 200 0 L 200 100 L 0 100 Z".to_string(),
                fill: project::Property::new("Fill", Color::WHITE),
                fill_gradient: None,
                stroke: project::Property::new("Stroke", Color::TRANSPARENT),
                stroke_width: project::Property::new("Stroke Width", 2.0),
                line_cap: "round".to_string(),
                line_join: "round".to_string(),
                stroke_position: "center".to_string(),
                dash: project::Property::new("Dash", 0.0),
                dash_gap: project::Property::new("Dash Gap", 0.0),
                dash_offset: project::Property::new("Dash Offset", 0.0),
                width_profile: Vec::new(),
            },
            tc,
            out,
        );
        layer.effects.push(fx);
        comp.add_layer(layer).unwrap();
        project.add_composition(comp).unwrap();
        eval_first(&project, "c")
    }

    #[test]
    fn trim_path_halves_ink() {
        let plain = path_layer_with_fx(project::Effect::trim_path("t", 0.0, 100.0, 0.0));
        let half = path_layer_with_fx(project::Effect::trim_path("t", 25.0, 75.0, 0.0));
        let full = raster_content(&plain, 220.0, 120.0).expect("raster");
        let cut = raster_content(&half, 220.0, 120.0).expect("raster");
        let (a_full, a_cut) = (alpha_sum(&full), alpha_sum(&cut));
        assert!(a_full > 1.0, "rect outline must hold ink");
        // Half the perimeter trimmed: ink drops substantially but stays > 0.
        assert!(a_cut < a_full * 0.7, "trimmed {a_cut} vs full {a_full}");
        assert!(a_cut > a_full * 0.2, "trimmed {a_cut} vs full {a_full}");
    }

    fn posterize_graph_project() -> (Project, String) {
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let mut layer =
            project::Layer::solid("l1", "L", Color::rgba(0.7, 0.2, 0.9, 1.0), 100, 100, tc, tc);
        let mut fx = project::Effect::node_graph("ng");
        fx.set_node_graph(project::ModifierGraph {
            nodes: vec![
                project::ModifierNode::new("in", 0.0, 0.0, project::NodeKind::BaseValueIn),
                project::ModifierNode::new(
                    "po",
                    120.0,
                    0.0,
                    project::NodeKind::StockOp {
                        plugin: project::StockPlugin::Posterize,
                        params: vec![2.0],
                    },
                ),
                project::ModifierNode::new("out", 240.0, 0.0, project::NodeKind::Output),
            ],
            connections: vec![
                project::NodeConnection::new("in", "value", "po", "in"),
                project::NodeConnection::new("po", "value", "out", "result"),
            ],
        });
        layer.effects.push(fx);
        comp.add_layer(layer).unwrap();
        project.add_composition(comp).unwrap();
        (project, "c".to_string())
    }

    #[test]
    fn node_graph_effect_runs_per_pixel() {
        let (project, comp_id) = posterize_graph_project();
        let layer = eval_first(&project, &comp_id);
        let eff = &layer
            .effects
            .iter()
            .find(|e| e.id == "ng")
            .expect("ng effect");
        assert!(matches!(eff.effect_type, EvaluatedEffectType::NodeGraph {}));
        assert!(eff.graph.is_some(), "evaluator must carry the inline graph");
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 64.0,
            res_h: 64.0,
            duration_s: 5.0,
            playing: false,
        };
        let mut buf = FloatBuf::clear(64, 64);
        let src = Px::from_color(Color::rgba(0.7, 0.2, 0.9, 1.0));
        for p in buf.px.iter_mut() {
            *p = src;
        }
        apply_layer_fx(
            &mut buf,
            64.0,
            64.0,
            std::slice::from_ref(eff),
            &ctx,
            false,
            true,
        );
        let p = buf.px[0];
        // Posterize to a 2-level grid with endpoints: 0.7 → 1.0,
        // 0.2 → 0.0, 0.9 → 1.0; alpha passes untouched.
        assert!(p.r > 0.99, "r={}", p.r);
        assert!(p.g < 1e-4, "g={}", p.g);
        assert!(p.b > 0.99, "b={}", p.b);
        assert!((p.a - 1.0).abs() < 1e-4, "a={}", p.a);
    }

    #[test]
    fn graph_edit_invalidates_cache_key() {
        let (mut project, comp_id) = posterize_graph_project();
        let l1 = eval_first(&project, &comp_id);
        let k1 = layer_cache_key(&l1, 0, 100, 100, false, 0);
        let fx = project.compositions[0].layers[0]
            .effects
            .iter_mut()
            .find(|e| e.id == "ng")
            .expect("effect");
        fx.set_node_graph(project::ModifierGraph::default_passthrough());
        let l2 = eval_first(&project, &comp_id);
        let k2 = layer_cache_key(&l2, 0, 100, 100, false, 0);
        assert_ne!(k1, k2, "graph edit must change the cache key");
    }

    #[test]
    fn sine_path_displaces_ink() {
        let plain = path_layer_with_fx(project::Effect::sine_path("s", 0.0, 1.0, 0.0));
        let waved = path_layer_with_fx(project::Effect::sine_path("s", 20.0, 2.0, 0.0));
        let still = raster_content(&plain, 220.0, 120.0).expect("raster");
        let wavy = raster_content(&waved, 220.0, 120.0).expect("raster");
        // Zero amplitude leaves the frame alone (covered by unit behavior);
        // the wave itself must hold ink but moved.
        assert!(alpha_sum(&wavy) > 1.0, "waved outline must hold ink");
        // Wave pushes ink outside the flat rect rows: some pixel must differ.
        let diff = still
            .px
            .iter()
            .zip(wavy.px.iter())
            .map(|(a, b)| (a.a - b.a).abs())
            .fold(0.0f32, f32::max);
        assert!(diff > 0.05, "sine must move ink");
    }

    #[test]
    fn instance_path_repeats_motif() {
        let one = path_layer_with_fx(project::Effect::instance_path(
            "i", 1.0, 100.0, 0.0, 100.0, 100.0,
        ));
        let three = path_layer_with_fx(project::Effect::instance_path(
            "i", 3.0, 100.0, 0.0, 100.0, 100.0,
        ));
        let single = raster_content(&one, 220.0, 120.0).expect("raster");
        let triple = raster_content(&three, 220.0, 120.0).expect("raster");
        let (a1, a3) = (alpha_sum(&single), alpha_sum(&triple));
        assert!(a1 > 1.0, "single stamp must hold ink");
        // Three stamps along the rect perimeter hold clearly more ink.
        assert!(a3 > a1 * 1.5, "triple {a3} vs single {a1}");
    }

    fn open_stroke_project(
        line_cap: &str,
        line_join: &str,
        dash: f32,
        dash_gap: f32,
        dash_offset: f32,
    ) -> (Project, String) {
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        // Horizontal open path: arclength == x - 20, nib 4.
        comp.add_layer(project::Layer::shape(
            "l1",
            "L",
            project::ShapeType::Path {
                path_data: "M 20 30 L 80 30".to_string(),
                fill: project::Property::new("Fill", Color::TRANSPARENT),
                fill_gradient: None,
                stroke: project::Property::new("Stroke", Color::rgb(1.0, 0.0, 0.0)),
                stroke_width: project::Property::new("Stroke Width", 4.0),
                line_cap: line_cap.to_string(),
                line_join: line_join.to_string(),
                stroke_position: "center".to_string(),
                dash: project::Property::new("Dash", dash),
                dash_gap: project::Property::new("Dash Gap", dash_gap),
                dash_offset: project::Property::new("Dash Offset", dash_offset),
                width_profile: Vec::new(),
            },
            tc,
            out,
        ))
        .unwrap();
        project.add_composition(comp).unwrap();
        (project, "c".to_string())
    }

    /// Content raster for the open-stroke project: the path frame pads by
    /// 8px, so path (x, 30) lands at buffer (x - 12, 8).
    fn open_stroke_content(project: &Project, comp_id: &str) -> FloatBuf {
        use std::collections::HashMap;
        let layer = eval_first(project, comp_id);
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (base_w, base_h) = layer_base_dims(&layer, 1920.0, 1080.0, &assets);
        raster_content(&layer, base_w, base_h).expect("content")
    }

    #[test]
    fn stroke_caps_clip_or_extend_open_ends() {
        // Round (default): nib discs extend past the end point (x=20).
        let (project, comp_id) = open_stroke_project("round", "round", 0.0, 0.0, 0.0);
        let buf = open_stroke_content(&project, &comp_id);
        assert!(buf.get(38, 8).a > 0.5, "mid-line must hold ink");
        assert!(buf.get(4, 8).a > 0.1, "round cap extends past x=20");
        // Butt: flat cut at the end point.
        let (project, comp_id) = open_stroke_project("butt", "round", 0.0, 0.0, 0.0);
        let buf = open_stroke_content(&project, &comp_id);
        assert!(buf.get(38, 8).a > 0.5, "mid-line must hold ink");
        assert!(buf.get(3, 8).a < 0.05, "butt cap must not pass x=20");
        assert!(buf.get(9, 8).a > 0.5, "butt cap keeps the line start");
        // Square: extends one nib, flat.
        let (project, comp_id) = open_stroke_project("square", "round", 0.0, 0.0, 0.0);
        let buf = open_stroke_content(&project, &comp_id);
        assert!(buf.get(5, 8).a > 0.1, "square cap extends toward x=16");
        assert!(buf.get(3, 8).a < 0.05, "square cap stops at x=16");
    }

    #[test]
    fn stroke_dash_gates_along_arclength() {
        // dash 10 / gap 14 from x=20: islands [20,30), [44,54); the gap
        // probe sits farther than one nib from any island (disc bleed).
        let (project, comp_id) = open_stroke_project("round", "round", 10.0, 14.0, 0.0);
        let buf = open_stroke_content(&project, &comp_id);
        assert!(buf.get(11, 8).a > 0.3, "dash island must hold ink");
        assert!(buf.get(25, 8).a < 0.05, "dash gap must stay transparent");
        assert!(buf.get(35, 8).a > 0.3, "second island must hold ink");
    }

    #[test]
    fn stroke_joins_shape_angled_vertices() {
        // Open V with an ~83° apex (path apex (60,15) → buf (48,8), nib
        // 4): the bevel chord cuts cover above buf row 5 while round and
        // miter keep it. (With disc-stamp coverage the miter spike hides
        // inside the round envelope, so miter ≈ round here by design.)
        let v_project = |join: &str| {
            let mut project = Project::new("p", "P");
            let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
            let tc = TimeCode::from_frames(0, 30.0);
            let out = TimeCode::from_frames(150, 30.0);
            comp.add_layer(project::Layer::shape(
                "l1",
                "L",
                project::ShapeType::Path {
                    path_data: "M 20 50 L 60 15 L 100 50".to_string(),
                    fill: project::Property::new("Fill", Color::TRANSPARENT),
                    fill_gradient: None,
                    stroke: project::Property::new("Stroke", Color::rgb(1.0, 0.0, 0.0)),
                    stroke_width: project::Property::new("Stroke Width", 4.0),
                    line_cap: "round".to_string(),
                    line_join: join.to_string(),
                    stroke_position: "center".to_string(),
                    dash: project::Property::new("Dash", 0.0),
                    dash_gap: project::Property::new("Dash Gap", 0.0),
                    dash_offset: project::Property::new("Dash Offset", 0.0),
                    width_profile: Vec::new(),
                },
                tc,
                out,
            ))
            .unwrap();
            project.add_composition(comp).unwrap();
            open_stroke_content(&project, "c")
        };
        let miter = v_project("miter");
        assert!(miter.get(48, 4).a > 0.2, "miter keeps the apex cover");
        let bevel = v_project("bevel");
        assert!(bevel.get(48, 4).a < 0.05, "bevel must cut the apex flat");
        let round = v_project("round");
        assert!(round.get(48, 4).a > 0.2, "round bulge covers the apex");
        // All three keep the arms themselves inked.
        for buf in [&miter, &bevel, &round] {
            assert!(buf.get(28, 25).a > 0.3, "arms must hold ink");
        }
    }

    #[test]
    fn stroke_width_profile_tapers_along_path() {
        use std::collections::HashMap;
        // Horizontal open path, nib 4, ramp profile (pinched start, full
        // end): the far end carries ink well off the centerline while the
        // start stays thin. Frame pads x by 12 (path 20..80 -> buf 8..68).
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        comp.add_layer(project::Layer::shape(
            "l1",
            "L",
            project::ShapeType::Path {
                path_data: "M 20 30 L 80 30".to_string(),
                fill: project::Property::new("Fill", Color::TRANSPARENT),
                fill_gradient: None,
                stroke: project::Property::new("Stroke", Color::rgb(1.0, 0.0, 0.0)),
                stroke_width: project::Property::new("Stroke Width", 4.0),
                stroke_position: "center".to_string(),
                line_cap: "round".to_string(),
                line_join: "round".to_string(),
                dash: project::Property::new("Dash", 0.0),
                dash_gap: project::Property::new("Dash Gap", 0.0),
                dash_offset: project::Property::new("Dash Offset", 0.0),
                width_profile: vec![
                    project::ProfilePoint::new(0.0, 0.0),
                    project::ProfilePoint::new(1.0, 1.0),
                ],
            },
            tc,
            out,
        ))
        .unwrap();
        project.add_composition(comp).unwrap();
        let layer = eval_first(&project, "c");
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (base_w, base_h) = layer_base_dims(&layer, 1920.0, 1080.0, &assets);
        let buf = raster_content(&layer, base_w, base_h).expect("content");
        // Path y=30 -> buf y=8. Far end (x=74 -> buf 62) inks 3px off the
        // line (nib ~3.8); start (x=26 -> buf 14) does not (nib ~0.2).
        assert!(buf.get(62, 5).a > 0.1, "wide end must ink off-center");
        assert!(buf.get(14, 5).a < 0.05, "pinched start must stay thin");
        assert!(buf.get(38, 8).a > 0.3, "middle must hold ink");
    }

    #[test]
    fn stroke_position_inner_keeps_center_outer_drops() {
        use std::collections::HashMap;
        // Red fill + black inner stroke (width 8): edge band black,
        // deep center red.
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        comp.add_layer(project::Layer::shape(
            "l1",
            "L",
            project::ShapeType::Rectangle {
                width: project::Property::new("W", 60.0),
                height: project::Property::new("H", 60.0),
                corner_radius: project::Property::new("R", 0.0),
                size_linked: true,
                fill: project::Property::new("Fill", Color::rgb(1.0, 0.0, 0.0)),
                fill_gradient: None,
                stroke: project::Property::new("Stroke", Color::rgb(0.0, 0.0, 0.0)),
                stroke_width: project::Property::new("Stroke Width", 8.0),
                stroke_position: "inner".to_string(),
                line_cap: "round".to_string(),
                line_join: "round".to_string(),
                dash: project::Property::new("Dash", 0.0),
                dash_gap: project::Property::new("Dash Gap", 0.0),
                dash_offset: project::Property::new("Dash Offset", 0.0),
                width_profile: Vec::new(),
            },
            tc,
            out,
        ))
        .unwrap();
        project.add_composition(comp).unwrap();
        let layer = eval_first(&project, "c");
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (base_w, base_h) = layer_base_dims(&layer, 1920.0, 1080.0, &assets);
        let (buf, _avg, empty) = rasterize_layer(RasterizeLayerArgs {
            layer: &layer,
            base_w,
            base_h,
            out_w: 64,
            out_h: 64,
            comp_w: 1920.0,
            comp_h: 1080.0,
            backdrop: Color::BLACK,
            backdrop_buf: None,
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &assets,
            stack: None,
        });
        assert!(!empty);
        let edge = buf.get(3, 32);
        assert!(
            edge.a > 0.5 && edge.r < 0.5,
            "inner edge band must be black: {edge:?}"
        );
        let center = buf.get(32, 32);
        assert!(
            center.r > 0.9 && center.g < 0.1,
            "center must stay red fill: {center:?}"
        );
    }

    #[test]
    fn stroke_position_outer_keeps_fill() {
        use std::collections::HashMap;
        // Red fill + black outer stroke (width 8): outer band black,
        // interior fill must stay visible (the mask only trims the stroke).
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        comp.add_layer(project::Layer::shape(
            "l1",
            "L",
            project::ShapeType::Rectangle {
                width: project::Property::new("W", 60.0),
                height: project::Property::new("H", 60.0),
                corner_radius: project::Property::new("R", 0.0),
                size_linked: true,
                fill: project::Property::new("Fill", Color::rgb(1.0, 0.0, 0.0)),
                fill_gradient: None,
                stroke: project::Property::new("Stroke", Color::rgb(0.0, 0.0, 0.0)),
                stroke_width: project::Property::new("Stroke Width", 8.0),
                stroke_position: "outer".to_string(),
                line_cap: "round".to_string(),
                line_join: "round".to_string(),
                dash: project::Property::new("Dash", 0.0),
                dash_gap: project::Property::new("Dash Gap", 0.0),
                dash_offset: project::Property::new("Dash Offset", 0.0),
                width_profile: Vec::new(),
            },
            tc,
            out,
        ))
        .unwrap();
        project.add_composition(comp).unwrap();
        let layer = eval_first(&project, "c");
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (base_w, base_h) = layer_base_dims(&layer, 1920.0, 1080.0, &assets);
        let (buf, _avg, empty) = rasterize_layer(RasterizeLayerArgs {
            layer: &layer,
            base_w,
            base_h,
            out_w: 76,
            out_h: 76,
            comp_w: 1920.0,
            comp_h: 1080.0,
            backdrop: Color::BLACK,
            backdrop_buf: None,
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &assets,
            stack: None,
        });
        assert!(!empty);
        let band = buf.get(3, 38);
        assert!(
            band.a > 0.5 && band.r < 0.5 && band.g < 0.5,
            "outer band must be black stroke: {band:?}"
        );
        let center = buf.get(38, 38);
        assert!(
            center.a > 0.9 && center.r > 0.9 && center.g < 0.1,
            "center must stay red fill: {center:?}"
        );
    }

    #[test]
    fn stroke_position_outer_expands_box() {
        use std::collections::HashMap;
        // Transparent fill + red outer stroke (width 8) on a 60px rect:
        // the box grows to 76, the interior stays empty, the outer band inks.
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        comp.add_layer(project::Layer::shape(
            "l1",
            "L",
            project::ShapeType::Rectangle {
                width: project::Property::new("W", 60.0),
                height: project::Property::new("H", 60.0),
                corner_radius: project::Property::new("R", 0.0),
                size_linked: true,
                fill: project::Property::new("Fill", Color::TRANSPARENT),
                fill_gradient: None,
                stroke: project::Property::new("Stroke", Color::rgb(1.0, 0.0, 0.0)),
                stroke_width: project::Property::new("Stroke Width", 8.0),
                stroke_position: "outer".to_string(),
                line_cap: "round".to_string(),
                line_join: "round".to_string(),
                dash: project::Property::new("Dash", 0.0),
                dash_gap: project::Property::new("Dash Gap", 0.0),
                dash_offset: project::Property::new("Dash Offset", 0.0),
                width_profile: Vec::new(),
            },
            tc,
            out,
        ))
        .unwrap();
        project.add_composition(comp).unwrap();
        let layer = eval_first(&project, "c");
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (base_w, base_h) = layer_base_dims(&layer, 1920.0, 1080.0, &assets);
        assert!(
            (base_w - 76.0).abs() < 1e-3 && (base_h - 76.0).abs() < 1e-3,
            "outer box must grow by 2*nib: {base_w}x{base_h}"
        );
        let (buf, _avg, empty) = rasterize_layer(RasterizeLayerArgs {
            layer: &layer,
            base_w,
            base_h,
            out_w: 76,
            out_h: 76,
            comp_w: 1920.0,
            comp_h: 1080.0,
            backdrop: Color::BLACK,
            backdrop_buf: None,
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &assets,
            stack: None,
        });
        assert!(!empty, "outer stroke must hold ink");
        // Outer band (pad region, x < 8) inks; deep interior stays empty.
        let band = buf.get(3, 38);
        assert!(
            band.a > 0.1 && band.r > 0.5,
            "outer band must ink: {band:?}"
        );
        assert!(buf.get(38, 38).a < 0.05, "interior must stay transparent");
        assert!(
            buf.get(14, 38).a < 0.05,
            "shape interior (no fill) must stay transparent"
        );
    }

    #[test]
    fn trim_path_applies_to_rect_stroke() {
        use std::collections::HashMap;
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let mut layer = project::Layer::shape(
            "l1",
            "L",
            project::ShapeType::Rectangle {
                width: project::Property::new("W", 60.0),
                height: project::Property::new("H", 60.0),
                corner_radius: project::Property::new("R", 0.0),
                size_linked: true,
                fill: project::Property::new("Fill", Color::TRANSPARENT),
                fill_gradient: None,
                stroke: project::Property::new("Stroke", Color::rgb(1.0, 0.0, 0.0)),
                stroke_width: project::Property::new("Stroke Width", 4.0),
                line_cap: "round".to_string(),
                line_join: "round".to_string(),
                stroke_position: "center".to_string(),
                dash: project::Property::new("Dash", 0.0),
                dash_gap: project::Property::new("Dash Gap", 0.0),
                dash_offset: project::Property::new("Dash Offset", 0.0),
                width_profile: Vec::new(),
            },
            tc,
            out,
        );
        // 50–100% of the clockwise perimeter starting top-left: right
        // edge (25–50%) drops out, left edge (75–100%) stays.
        layer
            .effects
            .push(project::Effect::trim_path("t", 50.0, 100.0, 0.0));
        comp.add_layer(layer).unwrap();
        project.add_composition(comp).unwrap();
        let layer = eval_first(&project, "c");
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (base_w, base_h) = layer_base_dims(&layer, 1920.0, 1080.0, &assets);
        let (buf, _avg, empty) = rasterize_layer(RasterizeLayerArgs {
            layer: &layer,
            base_w,
            base_h,
            out_w: 64,
            out_h: 64,
            comp_w: 1920.0,
            comp_h: 1080.0,
            backdrop: Color::BLACK,
            backdrop_buf: None,
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &assets,
            stack: None,
        });
        assert!(!empty, "trimmed rect must hold ink");
        assert!(
            buf.get(2, 32).a > 0.1,
            "left edge survives the trim: {:?}",
            buf.get(2, 32)
        );
        assert!(
            buf.get(61, 32).a < 0.05,
            "right edge is trimmed away: {:?}",
            buf.get(61, 32)
        );
    }

    fn masked_solid_project(mode: project::MaskMode, invert: bool) -> (Project, String) {
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let mut layer = project::Layer::solid("l1", "L", Color::WHITE, 100, 100, tc, out);
        let mut mask =
            project::Mask::with_path("m1", "M", project::Path::rectangle(0.0, 0.0, 50.0, 100.0));
        mask.mode = mode;
        mask.invert = invert;
        layer.masks.push(mask);
        comp.add_layer(layer).unwrap();
        project.add_composition(comp).unwrap();
        (project, "c".to_string())
    }

    fn rasterize_l1(project: &Project, comp_id: &str) -> (FloatBuf, bool) {
        use std::collections::HashMap;
        let layer = eval_first(project, comp_id);
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (buf, _avg, empty) = rasterize_layer(RasterizeLayerArgs {
            layer: &layer,
            base_w: 100.0,
            base_h: 100.0,
            out_w: 100,
            out_h: 100,
            comp_w: 1920.0,
            comp_h: 1080.0,
            backdrop: Color::BLACK,
            backdrop_buf: None,
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &assets,
            stack: None,
        });
        (buf, empty)
    }

    #[test]
    fn shape_stroke_changes_cache_key() {
        // Stroke edits must invalidate the cached bitmap (stale-key
        // regression: the key used to hash fill only).
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let rect = |sw: f32, cap: &str, pos: &str| {
            project::Layer::shape(
                "l1",
                "L",
                project::ShapeType::Rectangle {
                    width: project::Property::new("W", 60.0),
                    height: project::Property::new("H", 60.0),
                    corner_radius: project::Property::new("R", 0.0),
                    size_linked: true,
                    fill: project::Property::new("Fill", Color::WHITE),
                    fill_gradient: None,
                    stroke: project::Property::new("Stroke", Color::rgb(1.0, 0.0, 0.0)),
                    stroke_width: project::Property::new("Stroke Width", sw),
                    line_cap: cap.to_string(),
                    line_join: "round".to_string(),
                    stroke_position: pos.to_string(),
                    dash: project::Property::new("Dash", 0.0),
                    dash_gap: project::Property::new("Dash Gap", 0.0),
                    dash_offset: project::Property::new("Dash Offset", 0.0),
                    width_profile: Vec::new(),
                },
                tc,
                out,
            )
        };
        let key_of = |layer: &project::Layer| {
            let mut p = Project::new("p", "P");
            let mut c = Composition::hd_1080p_30fps("c", "C", 5.0);
            c.add_layer(layer.clone()).unwrap();
            p.add_composition(c).unwrap();
            let eval = eval_first(&p, "c");
            layer_cache_key(&eval, 0, 64, 64, false, 0)
        };
        let base = key_of(&rect(4.0, "round", "center"));
        assert_eq!(
            base,
            key_of(&rect(4.0, "round", "center")),
            "identical strokes share cache"
        );
        assert_ne!(
            base,
            key_of(&rect(8.0, "round", "center")),
            "width must invalidate"
        );
        assert_ne!(
            base,
            key_of(&rect(4.0, "butt", "center")),
            "cap must invalidate"
        );
        assert_ne!(
            base,
            key_of(&rect(4.0, "round", "outer")),
            "position must invalidate"
        );
    }

    #[test]
    fn rect_and_ellipse_stroke_outlines_transparent_fill() {
        use std::collections::HashMap;
        let red = Color::rgb(1.0, 0.0, 0.0);
        for shape_type in [
            project::ShapeType::Rectangle {
                width: project::Property::new("W", 60.0),
                height: project::Property::new("H", 60.0),
                corner_radius: project::Property::new("R", 8.0),
                fill: project::Property::new("Fill", Color::TRANSPARENT),
                fill_gradient: None,
                stroke: project::Property::new("Stroke", red),
                stroke_width: project::Property::new("Stroke Width", 4.0),
                size_linked: true,
                line_cap: "round".to_string(),
                line_join: "round".to_string(),
                stroke_position: "center".to_string(),
                dash: project::Property::new("Dash", 0.0),
                dash_gap: project::Property::new("Dash Gap", 0.0),
                dash_offset: project::Property::new("Dash Offset", 0.0),
                width_profile: Vec::new(),
            },
            // Sharp corners take the fill-only fast path in
            // `rasterize_layer` — the stroke must opt out of it.
            project::ShapeType::Rectangle {
                width: project::Property::new("W", 60.0),
                height: project::Property::new("H", 60.0),
                corner_radius: project::Property::new("R", 0.0),
                fill: project::Property::new("Fill", Color::TRANSPARENT),
                fill_gradient: None,
                stroke: project::Property::new("Stroke", red),
                stroke_width: project::Property::new("Stroke Width", 4.0),
                size_linked: true,
                line_cap: "round".to_string(),
                line_join: "round".to_string(),
                stroke_position: "center".to_string(),
                dash: project::Property::new("Dash", 0.0),
                dash_gap: project::Property::new("Dash Gap", 0.0),
                dash_offset: project::Property::new("Dash Offset", 0.0),
                width_profile: Vec::new(),
            },
            project::ShapeType::Ellipse {
                radius_x: project::Property::new("RX", 30.0),
                radius_y: project::Property::new("RY", 30.0),
                fill: project::Property::new("Fill", Color::TRANSPARENT),
                fill_gradient: None,
                stroke: project::Property::new("Stroke", red),
                stroke_width: project::Property::new("Stroke Width", 4.0),
                size_linked: true,
                line_cap: "round".to_string(),
                line_join: "round".to_string(),
                stroke_position: "center".to_string(),
                dash: project::Property::new("Dash", 0.0),
                dash_gap: project::Property::new("Dash Gap", 0.0),
                dash_offset: project::Property::new("Dash Offset", 0.0),
                width_profile: Vec::new(),
            },
        ] {
            let mut project = Project::new("p", "P");
            let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
            let tc = TimeCode::from_frames(0, 30.0);
            let out = TimeCode::from_frames(150, 30.0);
            comp.add_layer(project::Layer::shape("l1", "L", shape_type, tc, out))
                .unwrap();
            project.add_composition(comp).unwrap();
            let layer = eval_first(&project, "c");
            let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
            let (base_w, base_h) = layer_base_dims(&layer, 1920.0, 1080.0, &assets);
            let (buf, _avg, empty) = rasterize_layer(RasterizeLayerArgs {
                layer: &layer,
                base_w,
                base_h,
                out_w: 64,
                out_h: 64,
                comp_w: 1920.0,
                comp_h: 1080.0,
                backdrop: Color::BLACK,
                backdrop_buf: None,
                time_s: 0.0,
                frame: 0,
                playing: false,
                duration_s: 5.0,
                assets: &assets,
                stack: None,
            });
            assert!(
                !empty,
                "stroked shape must hold ink (base {base_w}x{base_h}, buf {}x{})",
                buf.w, buf.h
            );
            // Center stays transparent (no fill, stroke lives on the outline).
            assert!(
                buf.get(32, 32).a < 0.05,
                "center must stay transparent: {:?}",
                buf.get(32, 32)
            );
            // Outline carries red ink.
            let edge = buf.get(2, 32);
            assert!(
                edge.a > 0.1 && edge.r > 0.5,
                "edge must be stroked: {edge:?}"
            );
        }
    }

    #[test]
    fn masked_solid_add_keeps_inside_transparent_outside() {
        let (project, comp_id) = masked_solid_project(project::MaskMode::Add, false);
        let (buf, empty) = rasterize_l1(&project, &comp_id);
        assert!(!empty, "masked solid must hold ink");
        // Inside the mask (left half): opaque white.
        let inside = buf.get(25, 50);
        assert!(inside.a > 0.9 && inside.r > 0.9, "{inside:?}");
        // Outside the mask (right half): transparent (no black-opaque artifact).
        assert!(buf.get(75, 50).a < 0.01, "{:?}", buf.get(75, 50));
        // Every surviving pixel is white: no black artifacts anywhere.
        for p in buf.px.iter().filter(|p| p.a > 0.5) {
            assert!(p.r > 0.9 && p.g > 0.9 && p.b > 0.9, "{p:?}");
        }
    }

    #[test]
    fn masked_solid_subtract_and_invert_mirror() {
        let (project, comp_id) = masked_solid_project(project::MaskMode::Subtract, false);
        let (buf, empty) = rasterize_l1(&project, &comp_id);
        assert!(!empty);
        assert!(buf.get(25, 50).a < 0.01, "subtracted interior must clear");
        assert!(buf.get(75, 50).a > 0.9, "subtracted exterior must stay");
        for p in buf.px.iter().filter(|p| p.a > 0.5) {
            assert!(p.r > 0.9 && p.g > 0.9 && p.b > 0.9, "{p:?}");
        }
        let (project, comp_id) = masked_solid_project(project::MaskMode::Add, true);
        let (buf, _) = rasterize_l1(&project, &comp_id);
        assert!(buf.get(25, 50).a < 0.01, "inverted interior must clear");
        assert!(buf.get(75, 50).a > 0.9, "inverted exterior must stay");
    }

    fn masked_solid_shaped_project(
        feather: f32,
        expansion: f32,
        opacity: f32,
    ) -> (Project, String) {
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let mut layer = project::Layer::solid("l1", "L", Color::WHITE, 100, 100, tc, out);
        let mut mask =
            project::Mask::with_path("m1", "M", project::Path::rectangle(10.0, 10.0, 80.0, 80.0));
        mask.feather.set_value(feather);
        mask.expansion.set_value(expansion);
        mask.opacity.set_value(opacity);
        layer.masks.push(mask);
        comp.add_layer(layer).unwrap();
        project.add_composition(comp).unwrap();
        (project, "c".to_string())
    }

    #[test]
    fn masked_text_and_shape_hold_ink() {
        use std::collections::HashMap;
        // Text layer with a wide Add mask: some glyph ink must survive, and
        // surviving ink must keep the fill color (no black artifacts).
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let mut text = project::Layer::text(
            "l1",
            "T",
            project::TextLayerArgs {
                text: ("Hello World").into(),
                font_family: ("Arial").into(),
                font_size: 48.0,
                fill_color: Color::WHITE,
                in_point: tc,
                out_point: out,
            },
        );
        text.masks.push(project::Mask::with_path(
            "m1",
            "M",
            project::Path::rectangle(-1000.0, -1000.0, 2000.0, 2000.0),
        ));
        comp.add_layer(text).unwrap();
        project.add_composition(comp).unwrap();
        let layer = eval_first(&project, "c");
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (base_w, base_h) = layer_base_dims(&layer, 1920.0, 1080.0, &assets);
        let (buf, _avg, empty) = rasterize_layer(RasterizeLayerArgs {
            layer: &layer,
            base_w,
            base_h,
            out_w: 64,
            out_h: 32,
            comp_w: 1920.0,
            comp_h: 1080.0,
            backdrop: Color::BLACK,
            backdrop_buf: None,
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &assets,
            stack: None,
        });
        assert!(!empty, "masked text must hold ink");
        let ink = buf.px.iter().filter(|p| p.a > 0.5).count();
        assert!(ink > 20, "masked text keeps glyph ink, got {ink}");
        for p in buf.px.iter().filter(|p| p.a > 0.5) {
            let (r, g, b) = (p.r / p.a, p.g / p.a, p.b / p.a);
            assert!(r > 0.9 && g > 0.9 && b > 0.9, "text ink stays white: {p:?}");
        }
    }

    #[test]
    fn tiny_mask_does_not_mark_layer_empty() {
        // A small but visible mask must still present the layer shell.
        use std::collections::HashMap;
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let mut layer = project::Layer::solid("l1", "L", Color::WHITE, 1920, 1080, tc, out);
        layer.masks.push(project::Mask::with_path(
            "m1",
            "M",
            project::Path::rectangle(900.0, 500.0, 120.0, 80.0),
        ));
        comp.add_layer(layer).unwrap();
        project.add_composition(comp).unwrap();
        let layer = eval_first(&project, "c");
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (buf, _avg, empty) = rasterize_layer(RasterizeLayerArgs {
            layer: &layer,
            base_w: 1920.0,
            base_h: 1080.0,
            out_w: 480,
            out_h: 270,
            comp_w: 1920.0,
            comp_h: 1080.0,
            backdrop: Color::BLACK,
            backdrop_buf: None,
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &assets,
            stack: None,
        });
        let ink = buf.px.iter().filter(|p| p.a > 0.05).count();
        assert!(ink > 100, "small mask keeps visible ink, got {ink}");
        assert!(!empty, "small mask must not mark the layer empty");
    }

    #[test]
    fn masked_blend_over_backdrop_stays_clean() {
        // Add-masked exotic blend over a solid backdrop buffer.
        use project::BlendMode;
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let mut top =
            project::Layer::solid("l1", "L", Color::rgb(1.0, 0.0, 0.0), 100, 100, tc, out);
        top.blend_mode = BlendMode::Multiply;
        top.masks.push(project::Mask::with_path(
            "m1",
            "M",
            project::Path::rectangle(0.0, 0.0, 50.0, 100.0),
        ));
        comp.add_layer(top).unwrap();
        project.add_composition(comp).unwrap();
        let layer = eval_first(&project, "c");
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let mut bg = FloatBuf::clear(100, 100);
        for p in bg.px.iter_mut() {
            *p = Px::from_color(Color::WHITE);
        }
        let (buf, _avg, empty) = rasterize_layer(RasterizeLayerArgs {
            layer: &layer,
            base_w: 100.0,
            base_h: 100.0,
            out_w: 100,
            out_h: 100,
            comp_w: 1920.0,
            comp_h: 1080.0,
            backdrop: Color::WHITE,
            backdrop_buf: Some(&bg),
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &assets,
            stack: None,
        });
        assert!(!empty);
        // Masked half: multiply red over white = red, opaque.
        let inside = buf.get(25, 50);
        assert!(
            inside.a > 0.9 && inside.r > 0.9 && inside.g < 0.1,
            "{inside:?}"
        );
        // Unmasked half: transparent (shows backdrop through the shell).
        assert!(buf.get(75, 50).a < 0.01, "{:?}", buf.get(75, 50));
    }

    #[test]
    fn masked_solid_feather_expansion_opacity_stay_clean() {
        for (feather, expansion, opacity) in [
            (8.0, 0.0, 100.0),
            (0.0, 6.0, 100.0),
            (0.0, 0.0, 50.0),
            (6.0, 4.0, 80.0),
        ] {
            let (project, comp_id) = masked_solid_shaped_project(feather, expansion, opacity);
            let (buf, empty) = rasterize_l1(&project, &comp_id);
            assert!(
                !empty,
                "shaped mask f={feather} e={expansion} o={opacity} must hold ink"
            );
            // Deep interior survives shaping.
            let center = buf.get(50, 50);
            assert!(
                center.a > 0.3,
                "center f={feather} e={expansion} o={opacity}: {center:?}"
            );
            // Far exterior stays clear.
            assert!(buf.get(2, 2).a < 0.01, "corner must stay clear");
            // No black-opaque artifacts anywhere (compare straight colors:
            // premultiplied edge pixels are legitimately gray).
            for p in buf.px.iter().filter(|p| p.a > 0.5) {
                let (r, g, b) = (p.r / p.a, p.g / p.a, p.b / p.a);
                assert!(
                    r > 0.9 && g > 0.9 && b > 0.9,
                    "f={feather} e={expansion} o={opacity}: {p:?}"
                );
            }
        }
    }

    #[test]
    fn test_layer_effect_padding_and_render_box() {
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let mut layer = project::Layer::solid("l1", "L", Color::WHITE, 200, 200, tc, out);

        let glow = project::Effect {
            id: "fx_glow".to_string(),
            name: "Outer Glow".to_string(),
            enabled: true,
            effect_type: project::EffectType::outer_glow(
                20.0,
                10.0,
                80.0,
                Color::rgb(0.0, 1.0, 0.0),
                50.0,
            ),
        };
        layer.effects.push(glow);
        comp.add_layer(layer).unwrap();
        project.add_composition(comp).unwrap();
        let eval_l = eval_first(&project, "c");

        let pad = layer_effect_padding(&eval_l, 200.0, 200.0);
        assert!(pad >= 60.0, "Expected padding >= 60.0 for glow, got {pad}");

        let local_box = layer_local_box(&eval_l, 200.0, 200.0);
        assert_eq!(local_box.min, Vec2::new(0.0, 0.0));
        assert_eq!(local_box.max, Vec2::new(200.0, 200.0));

        let render_box = layer_render_box(&eval_l, 200.0, 200.0);
        assert_eq!(render_box.min, Vec2::new(-pad, -pad));
        assert_eq!(render_box.max, Vec2::new(200.0 + pad, 200.0 + pad));
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let rw = (200.0 + pad * 2.0) as u32;
        let rh = (200.0 + pad * 2.0) as u32;
        let (buf, _avg, empty) = rasterize_layer(RasterizeLayerArgs {
            layer: &eval_l,
            base_w: 200.0,
            base_h: 200.0,
            out_w: rw,
            out_h: rh,
            comp_w: 1920.0,
            comp_h: 1080.0,
            backdrop: Color::BLACK,
            backdrop_buf: None,
            time_s: 0.0,
            frame: 0,
            playing: false,
            duration_s: 5.0,
            assets: &assets,
            stack: None,
        });
        assert!(!empty);
        let center = buf.get((rw / 2) as i32, (rh / 2) as i32);
        assert!(center.a > 0.9, "center must be opaque: {center:?}");

        let glow_pixel = buf.get((pad - 5.0) as i32, (rh / 2) as i32);
        assert!(
            glow_pixel.a > 0.01,
            "glow must expand beyond content boundary: {glow_pixel:?}"
        );
    }

    #[test]
    fn test_node_graph_padding_covers_spatial_transform() {
        use project::modifier::{ModifierGraph, ModifierNode, NodeConnection, NodeKind};
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let mut layer = project::Layer::solid("l1", "L", Color::WHITE, 200, 200, tc, out);
        layer.effects.push(project::Effect::new(
            "fx_graph",
            "Node Graph",
            project::EffectType::NodeGraph {
                graph: Some(ModifierGraph::default_passthrough()),
            },
        ));
        comp.add_layer(layer).unwrap();
        project.add_composition(comp).unwrap();
        let mut eval_l = eval_first(&project, "c");
        eval_l.effects.push(compositor::EvaluatedEffect {
            id: "fx_graph".to_string(),
            name: "Node Graph".to_string(),
            enabled: true,
            effect_type: compositor::EvaluatedEffectType::NodeGraph {},
            graph: Some(ModifierGraph {
                nodes: vec![
                    ModifierNode::new("in", 0.0, 0.0, NodeKind::BaseValueIn),
                    ModifierNode::new(
                        "xf",
                        120.0,
                        0.0,
                        NodeKind::Transform {
                            x: 0.1,
                            y: 0.0,
                            scale: 1.0,
                            rotation: 0.0,
                        },
                    ),
                    ModifierNode::new("out", 300.0, 0.0, NodeKind::Output),
                ],
                connections: vec![
                    NodeConnection::new("in", "value", "xf", "color"),
                    NodeConnection::new("xf", "value", "out", "result"),
                ],
            }),
        });
        let pad = layer_effect_padding(&eval_l, 200.0, 200.0);
        assert!(pad >= 20.0, "Transform node needs padding, got {pad}");
        let render_box = layer_render_box(&eval_l, 200.0, 200.0);
        assert_eq!(render_box.min, Vec2::new(-pad, -pad));
        assert_eq!(render_box.max, Vec2::new(200.0 + pad, 200.0 + pad));
    }

    #[test]
    fn test_text_outline_padding_covers_width_and_offset() {
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let mut layer = project::Layer::text(
            "l1",
            "T",
            project::TextLayerArgs {
                text: ("Hi").into(),
                font_family: ("Arial").into(),
                font_size: 64.0,
                fill_color: Color::WHITE,
                in_point: tc,
                out_point: out,
            },
        );
        let mut fx = project::Effect {
            id: "fx_ol".to_string(),
            name: "Text Outline".to_string(),
            enabled: true,
            effect_type: project::EffectType::text_outline(20.0, Color::BLACK),
        };
        if let project::EffectType::TextOutline { offset, .. } = &mut fx.effect_type {
            offset.set_value(6.0);
        }
        layer.effects.push(fx);
        comp.add_layer(layer).unwrap();
        project.add_composition(comp).unwrap();
        let eval_l = eval_first(&project, "c");
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (bw, bh) = layer_base_dims(&eval_l, 1920.0, 1080.0, &assets);
        let pad = layer_effect_padding(&eval_l, bw, bh);
        assert!(
            pad >= 26.0,
            "outline width 20 + offset 6 needs pad >= 26, got {pad}"
        );
        // The render box must contain the padded box on every side.
        let render_box = layer_render_box(&eval_l, bw, bh);
        let local_box = layer_local_box(&eval_l, bw, bh);
        assert!(render_box.min.x <= local_box.min.x - pad + 1.0);
        assert!(render_box.max.x >= local_box.max.x + pad - 1.0);
    }

    #[test]
    fn test_perspective_padding_grows_with_skew() {
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let mut layer = project::Layer::solid("l1", "L", Color::WHITE, 200, 200, tc, out);
        layer.effects.push(project::Effect {
            id: "fx_p".to_string(),
            name: "Perspective".to_string(),
            enabled: true,
            effect_type: project::EffectType::perspective(30.0, 0.0),
        });
        comp.add_layer(layer).unwrap();
        project.add_composition(comp).unwrap();
        let eval_l = eval_first(&project, "c");

        // tan(30deg) * 200 / 2 ~ 57.7: corners must fit inside the box.
        let pad = layer_effect_padding(&eval_l, 200.0, 200.0);
        assert!((pad - 58.0).abs() < 2.0, "skew pad follows tan: got {pad}");
        let render_box = layer_render_box(&eval_l, 200.0, 200.0);
        assert!(render_box.min.x < 0.0 && render_box.max.x > 200.0);
    }

    #[test]
    fn test_perspective_skew_loses_no_corners() {
        // Skew preserves area (det 1): lost alpha means cut corners.
        let mut project = Project::new("p", "P");
        let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
        let tc = TimeCode::from_frames(0, 30.0);
        let out = TimeCode::from_frames(150, 30.0);
        let mut layer = project::Layer::solid("l1", "L", Color::WHITE, 200, 200, tc, out);
        layer.effects.push(project::Effect {
            id: "fx_p".to_string(),
            name: "Perspective".to_string(),
            enabled: true,
            effect_type: project::EffectType::perspective(30.0, 0.0),
        });
        comp.add_layer(layer).unwrap();
        project.add_composition(comp).unwrap();
        let eval_l = eval_first(&project, "c");
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();

        let ink = |pad: f32| {
            let rw = (200.0 + pad * 2.0).max(1.0) as u32;
            let (buf, _, _) = rasterize_layer(RasterizeLayerArgs {
                layer: &eval_l,
                base_w: 200.0,
                base_h: 200.0,
                out_w: rw,
                out_h: rw,
                comp_w: 1920.0,
                comp_h: 1080.0,
                backdrop: Color::BLACK,
                backdrop_buf: None,
                time_s: 0.0,
                frame: 0,
                playing: false,
                duration_s: 5.0,
                assets: &assets,
                stack: None,
            });
            buf.px.iter().map(|p| p.a).sum::<f32>()
        };
        let skewed = ink(layer_effect_padding(&eval_l, 200.0, 200.0));
        // Baseline without the effect.
        let mut plain = eval_l.clone();
        plain.effects.clear();
        let plain_ink = {
            let (buf, _, _) = rasterize_layer(RasterizeLayerArgs {
                layer: &plain,
                base_w: 200.0,
                base_h: 200.0,
                out_w: 200,
                out_h: 200,
                comp_w: 1920.0,
                comp_h: 1080.0,
                backdrop: Color::BLACK,
                backdrop_buf: None,
                time_s: 0.0,
                frame: 0,
                playing: false,
                duration_s: 5.0,
                assets: &assets,
                stack: None,
            });
            buf.px.iter().map(|p| p.a).sum::<f32>()
        };
        assert!(
            (skewed - plain_ink).abs() / plain_ink < 0.05,
            "skew must preserve ink, lost corners otherwise: {skewed} vs {plain_ink}"
        );
    }

    #[test]
    fn test_large_blur_does_not_clamp() {
        let mut buf = FloatBuf::clear(200, 200);
        for y in 90..110 {
            for x in 90..110 {
                buf.put(
                    x,
                    y,
                    Px {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 1.0,
                    },
                );
            }
        }
        blur_buffer(&mut buf, 100.0);
        let edge = buf.get(10, 100);
        assert!(
            edge.a > 0.002,
            "large blur must spread wide to edges: {edge:?}"
        );
    }

    #[test]
    fn gpu_fx_chain_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        // No hardware here (CI, software adapter): the chain transparently
        // declines and this parity check has nothing to compare against.
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        // Opaque gradient + a transparent corner (alpha must survive both).
        let mut base = FloatBuf::clear(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let (r, g, b) = (x as f32 / 63.0, y as f32 / 63.0, 0.4);
                let a = if x > 48 && y > 48 { 0.0 } else { 1.0 };
                base.put(
                    x,
                    y,
                    Px {
                        r: r * a,
                        g: g * a,
                        b: b * a,
                        a,
                    },
                );
            }
        }
        let stock = |plugin: StockPlugin, params: Vec<f32>| EvaluatedEffect {
            graph: None,
            id: format!("fx_{plugin:?}"),
            name: format!("{plugin:?}"),
            enabled: true,
            effect_type: EvaluatedEffectType::Stock {
                plugin,
                params,
                colors: Vec::new(),
            },
        };
        let effects = vec![
            stock(StockPlugin::Posterize, vec![4.0]),
            stock(StockPlugin::TemperatureTint, vec![30.0, -20.0]),
            stock(StockPlugin::SpillSuppress, vec![50.0]),
            stock(StockPlugin::Scanlines, vec![3.0, 60.0]),
            stock(StockPlugin::Crop, vec![10.0, 10.0, 10.0, 10.0]),
        ];
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 64.0,
            res_h: 64.0,
            duration_s: 0.0,
            playing: false,
        };
        let mut cpu = base.clone();
        apply_layer_fx(&mut cpu, 64.0, 64.0, &effects, &ctx, false, true);
        let mut gpu = base.clone();
        apply_layer_fx(&mut gpu, 64.0, 64.0, &effects, &ctx, true, true);
        let mut worst = 0.0f32;
        for (c, g) in cpu.px.iter().zip(gpu.px.iter()) {
            for (cc, gg) in [c.r, c.g, c.b, c.a].into_iter().zip([g.r, g.g, g.b, g.a]) {
                worst = worst.max((cc - gg).abs());
            }
        }
        assert!(
            worst < 0.02,
            "GPU chain must match CPU within u8 rounding: {worst}"
        );
    }

    #[test]
    fn gpu_solid_fill_alpha_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        // Half-alpha strip over transparent background: fill off must clip
        // to the existing coverage on both paths; fill on overwrites.
        let mut base = FloatBuf::clear(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let a = if x < 32 { 0.5 } else { 0.0 };
                base.put(
                    x,
                    y,
                    Px {
                        r: 0.2 * a,
                        g: 0.2 * a,
                        b: 0.2 * a,
                        a,
                    },
                );
            }
        }
        let solid = |fill: f32| {
            vec![EvaluatedEffect {
                graph: None,
                id: "solid".to_string(),
                name: "Solid".to_string(),
                enabled: true,
                effect_type: EvaluatedEffectType::Stock {
                    plugin: StockPlugin::Solid,
                    params: vec![100.0, fill],
                    colors: vec![project::Color::rgb(1.0, 0.0, 0.0)],
                },
            }]
        };
        let worst_on = gpu_parity_worst(&base, &solid(1.0));
        let worst_off = gpu_parity_worst(&base, &solid(0.0));
        assert!(worst_on < 0.02, "solid fill must match CPU: {worst_on}");
        assert!(
            worst_off < 0.02,
            "solid no-fill must match CPU: {worst_off}"
        );
    }

    #[test]
    fn gpu_blur_chain_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        // Soft gradient + a transparent corner.
        let mut base = FloatBuf::clear(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let (r, g, b) = (x as f32 / 63.0, y as f32 / 63.0, 0.4);
                let a = if x > 48 && y > 48 { 0.0 } else { 1.0 };
                base.put(
                    x,
                    y,
                    Px {
                        r: r * a,
                        g: g * a,
                        b: b * a,
                        a,
                    },
                );
            }
        }
        let stock = |plugin: StockPlugin, params: Vec<f32>| EvaluatedEffect {
            graph: None,
            id: format!("fx_{plugin:?}"),
            name: format!("{plugin:?}"),
            enabled: true,
            effect_type: EvaluatedEffectType::Stock {
                plugin,
                params,
                colors: Vec::new(),
            },
        };
        let effects = vec![
            stock(StockPlugin::DirectionalBlur, vec![30.0, 12.0]),
            stock(StockPlugin::MotionBlur, vec![0.0, 9.0]),
            stock(StockPlugin::RadialBlur, vec![60.0, 30.0]),
            stock(StockPlugin::ZoomBlur, vec![60.0, 40.0]),
        ];
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 64.0,
            res_h: 64.0,
            duration_s: 0.0,
            playing: false,
        };
        let mut cpu = base.clone();
        apply_layer_fx(&mut cpu, 64.0, 64.0, &effects, &ctx, false, true);
        let mut gpu = base.clone();
        apply_layer_fx(&mut gpu, 64.0, 64.0, &effects, &ctx, true, true);
        let mut worst = 0.0f32;
        for (c, g) in cpu.px.iter().zip(gpu.px.iter()) {
            for (cc, gg) in [c.r, c.g, c.b, c.a].into_iter().zip([g.r, g.g, g.b, g.a]) {
                worst = worst.max((cc - gg).abs());
            }
        }
        assert!(
            worst < 0.03,
            "GPU blur chain must match CPU within tolerance: {worst}"
        );
    }

    #[test]
    fn gpu_box_defocus_chain_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        let mut base = FloatBuf::clear(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let (r, g, b) = (x as f32 / 63.0, y as f32 / 63.0, 0.4);
                let a = if x > 48 && y > 48 { 0.0 } else { 1.0 };
                base.put(
                    x,
                    y,
                    Px {
                        r: r * a,
                        g: g * a,
                        b: b * a,
                        a,
                    },
                );
            }
        }
        let stock = |plugin: StockPlugin, params: Vec<f32>| EvaluatedEffect {
            graph: None,
            id: format!("fx_{plugin:?}"),
            name: format!("{plugin:?}"),
            enabled: true,
            effect_type: EvaluatedEffectType::Stock {
                plugin,
                params,
                colors: Vec::new(),
            },
        };
        let effects = vec![
            stock(StockPlugin::BoxBlur, vec![7.0]),
            stock(StockPlugin::Defocus, vec![12.0]),
            stock(StockPlugin::BoxBlur, vec![40.0]),
        ];
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 64.0,
            res_h: 64.0,
            duration_s: 0.0,
            playing: false,
        };
        let mut cpu = base.clone();
        apply_layer_fx(&mut cpu, 64.0, 64.0, &effects, &ctx, false, true);
        let mut gpu = base.clone();
        apply_layer_fx(&mut gpu, 64.0, 64.0, &effects, &ctx, true, true);
        let mut worst = 0.0f32;
        for (c, g) in cpu.px.iter().zip(gpu.px.iter()) {
            for (cc, gg) in [c.r, c.g, c.b, c.a].into_iter().zip([g.r, g.g, g.b, g.a]) {
                worst = worst.max((cc - gg).abs());
            }
        }
        assert!(
            worst < 0.03,
            "GPU box/defocus chain must match CPU within tolerance: {worst}"
        );
    }

    #[test]
    fn gpu_bilateral_chain_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        // Soft gradient + a transparent corner (range weights + alpha
        // fringe are the stress: the straight intermediate keeps the
        // narrow-range fringe error inside the bar).
        let mut base = FloatBuf::clear(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let (r, g, b) = (x as f32 / 63.0, y as f32 / 63.0, 0.4);
                let a = if x > 48 && y > 48 { 0.0 } else { 1.0 };
                base.put(
                    x,
                    y,
                    Px {
                        r: r * a,
                        g: g * a,
                        b: b * a,
                        a,
                    },
                );
            }
        }
        let stock = |plugin: StockPlugin, params: Vec<f32>| EvaluatedEffect {
            graph: None,
            id: format!("fx_{plugin:?}"),
            name: format!("{plugin:?}"),
            enabled: true,
            effect_type: EvaluatedEffectType::Stock {
                plugin,
                params,
                colors: Vec::new(),
            },
        };
        for effects in [
            vec![stock(StockPlugin::Bilateral, vec![3.0, 30.0])],
            vec![stock(StockPlugin::Bilateral, vec![4.0, 15.0])],
            vec![stock(StockPlugin::Bilateral, vec![1.0, 30.0])],
            vec![stock(StockPlugin::Bilateral, vec![3.0, 100.0])],
        ] {
            let ctx = RasterFx {
                time_s: 0.0,
                frame: 0,
                res_w: 64.0,
                res_h: 64.0,
                duration_s: 0.0,
                playing: false,
            };
            let mut cpu = base.clone();
            apply_layer_fx(&mut cpu, 64.0, 64.0, &effects, &ctx, false, true);
            let mut gpu = base.clone();
            apply_layer_fx(&mut gpu, 64.0, 64.0, &effects, &ctx, true, true);
            let mut worst = 0.0f32;
            for (c, g) in cpu.px.iter().zip(gpu.px.iter()) {
                for (cc, gg) in [c.r, c.g, c.b, c.a].into_iter().zip([g.r, g.g, g.b, g.a]) {
                    worst = worst.max((cc - gg).abs());
                }
            }
            assert!(
                worst < 0.03,
                "GPU bilateral chain must match CPU within tolerance: {worst}"
            );
        }
    }

    #[test]
    fn gpu_color_chain_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        // Same hardware gate as the stock parity test above.
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        // Opaque gradient + a transparent corner (alpha must survive both).
        let mut base = FloatBuf::clear(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let (r, g, b) = (x as f32 / 63.0, y as f32 / 63.0, 0.4);
                let a = if x > 48 && y > 48 { 0.0 } else { 1.0 };
                base.put(
                    x,
                    y,
                    Px {
                        r: r * a,
                        g: g * a,
                        b: b * a,
                        a,
                    },
                );
            }
        }
        let fx = |id: &str, name: &str, effect_type: EvaluatedEffectType| EvaluatedEffect {
            graph: None,
            id: id.to_string(),
            name: name.to_string(),
            enabled: true,
            effect_type,
        };
        let effects = vec![
            fx(
                "bc",
                "Brightness & Contrast",
                EvaluatedEffectType::BrightnessContrast {
                    brightness: 12.0,
                    contrast: 25.0,
                },
            ),
            // Non-default tint colors exercise the packed color uniforms.
            fx(
                "tint",
                "Tint",
                EvaluatedEffectType::Tint {
                    map_black: Color::rgba(0.05, 0.1, 0.35, 1.0),
                    map_white: Color::rgba(1.0, 0.9, 0.7, 1.0),
                    amount: 80.0,
                },
            ),
            fx(
                "levels",
                "Levels",
                EvaluatedEffectType::Levels {
                    input_black: 16.0,
                    input_white: 235.0,
                    gamma: 1.4,
                    output_black: 0.0,
                    output_white: 255.0,
                },
            ),
            // No degenerate-span levels here: the chain declines those to
            // CPU (step would amplify u8 rounding); the renderer gate test
            // locks that behavior.
            // Negative shift exercises rem_euclid vs remainder parity.
            fx(
                "hsl",
                "Hue / Saturation",
                EvaluatedEffectType::HueSaturation {
                    hue_shift: -45.0,
                    saturation: 30.0,
                    lightness: -10.0,
                },
            ),
        ];
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 64.0,
            res_h: 64.0,
            duration_s: 0.0,
            playing: false,
        };
        let mut cpu = base.clone();
        apply_layer_fx(&mut cpu, 64.0, 64.0, &effects, &ctx, false, true);
        let mut gpu = base.clone();
        apply_layer_fx(&mut gpu, 64.0, 64.0, &effects, &ctx, true, true);
        let mut worst = 0.0f32;
        for (c, g) in cpu.px.iter().zip(gpu.px.iter()) {
            for (cc, gg) in [c.r, c.g, c.b, c.a].into_iter().zip([g.r, g.g, g.b, g.a]) {
                worst = worst.max((cc - gg).abs());
            }
        }
        assert!(
            worst < 0.02,
            "GPU color chain must match CPU within u8 rounding: {worst}"
        );
    }

    #[test]
    fn gpu_match_grade_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        // 3-zone gradient: dark red shadows, gray mids, bright blue highs.
        let mut base = FloatBuf::clear(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let t = y as f32 / 63.0;
                let (r, g, b) = if t < 0.33 {
                    (0.5, 0.05, 0.05)
                } else if t < 0.66 {
                    (0.5, 0.5, 0.5)
                } else {
                    (0.1, 0.1, 0.9)
                };
                base.put(x, y, Px { r, g, b, a: 1.0 });
            }
        }
        let fx = |id: &str, name: &str, effect_type: EvaluatedEffectType| EvaluatedEffect {
            graph: None,
            id: id.to_string(),
            name: name.to_string(),
            enabled: true,
            effect_type,
        };
        // Filled zones as resolve_match_stats would bake them; the
        // reference runs warm (+0.2 red per zone) so the grade moves.
        let zones = crate::effects::zone_avgs(&base);
        let mk = |c: [f32; 3]| Color::rgba(c[0], c[1], c[2], 1.0);
        let (rs, rm, rh) = (mk(zones.shadow), mk(zones.mid), mk(zones.high));
        let ref_warm = |c: Color| Color::rgba((c.r + 0.2).min(1.0), c.g, c.b, 1.0);
        let effects = vec![
            fx(
                "mc",
                "Match Color",
                EvaluatedEffectType::MatchColor {
                    reference_layer: "ref".to_string(),
                    amount: 80.0,
                    ref_shadow: ref_warm(rs),
                    ref_mid: ref_warm(rm),
                    ref_high: ref_warm(rh),
                    src_shadow: rs,
                    src_mid: rm,
                    src_high: rh,
                },
            ),
            fx(
                "ml",
                "Match Light",
                EvaluatedEffectType::MatchLight {
                    reference_layer: "ref".to_string(),
                    amount: 60.0,
                    ref_shadow: ref_warm(rs),
                    ref_mid: ref_warm(rm),
                    ref_high: ref_warm(rh),
                    src_shadow: rs,
                    src_mid: rm,
                    src_high: rh,
                },
            ),
        ];
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 64.0,
            res_h: 64.0,
            duration_s: 0.0,
            playing: false,
        };
        let mut cpu = base.clone();
        apply_layer_fx(&mut cpu, 64.0, 64.0, &effects, &ctx, false, true);
        let mut gpu = base.clone();
        apply_layer_fx(&mut gpu, 64.0, 64.0, &effects, &ctx, true, true);
        let mut worst = 0.0f32;
        for (c, g) in cpu.px.iter().zip(gpu.px.iter()) {
            for (cc, gg) in [c.r, c.g, c.b, c.a].into_iter().zip([g.r, g.g, g.b, g.a]) {
                worst = worst.max((cc - gg).abs());
            }
        }
        assert!(
            worst < 0.02,
            "GPU match grade must match CPU within u8 rounding: {worst}"
        );
        // The grade must actually move pixels (not a silent identity).
        let moved = cpu
            .px
            .iter()
            .zip(base.px.iter())
            .filter(|(a, b)| (a.r - b.r).abs() > 0.01)
            .count();
        assert!(
            moved > 1000,
            "match grade must shift the image, moved {moved}"
        );
    }

    #[test]
    fn gpu_contour_effects_match_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        // Opaque gradient with a transparent corner: contour for
        // inner-glow/rim, content for dither.
        let mut base = FloatBuf::clear(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let (r, g, b) = (x as f32 / 63.0, y as f32 / 63.0, 0.4);
                let a = if x > 48 && y > 48 { 0.0 } else { 1.0 };
                base.put(
                    x,
                    y,
                    Px {
                        r: r * a,
                        g: g * a,
                        b: b * a,
                        a,
                    },
                );
            }
        }
        let fx = |id: &str, name: &str, effect_type: EvaluatedEffectType| EvaluatedEffect {
            graph: None,
            id: id.to_string(),
            name: name.to_string(),
            enabled: true,
            effect_type,
        };
        let effects = vec![
            fx(
                "ig",
                "Inner Glow",
                EvaluatedEffectType::InnerGlow {
                    size: 40.0,
                    intensity: 80.0,
                    color: Color::rgba(1.0, 1.0, 1.0, 1.0),
                    blend: project::GlowBlend::Normal,
                },
            ),
            // No dither here: ordered thresholds flip on u8-quantized
            // gradients, so it correctly declines the GPU chain (CPU
            // kernel covered by the raster unit test).
            fx(
                "rim",
                "Rim Light",
                EvaluatedEffectType::RimLight {
                    mode: project::RimMode::Directional,
                    direction: 135.0,
                    width: 40.0,
                    color: Color::rgba(1.0, 1.0, 1.0, 1.0),
                    intensity: 80.0,
                    blend: project::GlowBlend::Normal,
                },
            ),
        ];
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 64.0,
            res_h: 64.0,
            duration_s: 0.0,
            playing: false,
        };
        let mut cpu = base.clone();
        apply_layer_fx(&mut cpu, 64.0, 64.0, &effects, &ctx, false, true);
        let mut gpu = base.clone();
        apply_layer_fx(&mut gpu, 64.0, 64.0, &effects, &ctx, true, true);
        let mut worst = 0.0f32;
        for (c, g) in cpu.px.iter().zip(gpu.px.iter()) {
            for (cc, gg) in [c.r, c.g, c.b, c.a].into_iter().zip([g.r, g.g, g.b, g.a]) {
                worst = worst.max((cc - gg).abs());
            }
        }
        assert!(
            worst < 0.02,
            "GPU contour effects must match CPU within u8 rounding: {worst}"
        );
        let moved = cpu
            .px
            .iter()
            .zip(base.px.iter())
            .filter(|(a, b)| (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs() > 0.01)
            .count();
        assert!(
            moved > 200,
            "contour effects must move pixels, moved {moved}"
        );
    }

    fn gpu_parity_base() -> FloatBuf {
        // Opaque gradient + a transparent corner (alpha must survive both).
        let mut base = FloatBuf::clear(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let (r, g, b) = (x as f32 / 63.0, y as f32 / 63.0, 0.4);
                let a = if x > 48 && y > 48 { 0.0 } else { 1.0 };
                base.put(
                    x,
                    y,
                    Px {
                        r: r * a,
                        g: g * a,
                        b: b * a,
                        a,
                    },
                );
            }
        }
        base
    }

    fn gpu_parity_worst(base: &FloatBuf, effects: &[compositor::EvaluatedEffect]) -> f32 {
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 64.0,
            res_h: 64.0,
            duration_s: 0.0,
            playing: false,
        };
        let mut cpu = base.clone();
        apply_layer_fx(&mut cpu, 64.0, 64.0, effects, &ctx, false, true);
        let mut gpu = base.clone();
        apply_layer_fx(&mut gpu, 64.0, 64.0, effects, &ctx, true, true);
        let mut worst = 0.0f32;
        for (c, g) in cpu.px.iter().zip(gpu.px.iter()) {
            for (cc, gg) in [c.r, c.g, c.b, c.a].into_iter().zip([g.r, g.g, g.b, g.a]) {
                worst = worst.max((cc - gg).abs());
            }
        }
        worst
    }

    /// Built-in aura chain: the GPU stages must serve the Outer Glow /
    /// Drop Shadow aura (flag flips for the blit stage to skip), keep the
    /// content strictly on top, and carry the authored tint.
    #[test]
    fn gpu_aura_chain_serves_glow_and_shadow() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        use project::Color;
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        let fx = |id: &str, effect_type: EvaluatedEffectType| EvaluatedEffect {
            graph: None,
            id: id.to_string(),
            name: id.to_string(),
            enabled: true,
            effect_type,
        };
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 64.0,
            res_h: 64.0,
            duration_s: 0.0,
            playing: false,
        };
        let mut base = FloatBuf::clear(64, 64);
        for y in 0..16 {
            for x in 0..16 {
                base.put(
                    x,
                    y,
                    Px {
                        r: 0.8,
                        g: 0.8,
                        b: 0.8,
                        a: 1.0,
                    },
                );
            }
        }
        // Outer glow: aura grows outward from the box; content untouched.
        let glow = vec![fx(
            "glow",
            EvaluatedEffectType::OuterGlow {
                size: 3.0,
                spread: 0.0,
                opacity: 100.0,
                color: Color::rgb(1.0, 0.0, 0.0),
                range: 0.0,
            },
        )];
        let mut gpu = base.clone();
        let aura_handled = apply_layer_fx(&mut gpu, 64.0, 64.0, &glow, &ctx, true, true);
        assert!(aura_handled, "GPU chain must serve the glow aura");
        for y in 0..16 {
            for x in 0..16 {
                let (c, g) = (base.get(x, y), gpu.get(x, y));
                assert!(
                    (c.r - g.r).abs() < 0.03
                        && (c.g - g.g).abs() < 0.03
                        && (c.b - g.b).abs() < 0.03
                        && (c.a - g.a).abs() < 0.03,
                    "content must sit on top untouched at ({x},{y}): {c:?} vs {g:?}"
                );
            }
        }
        let near = gpu.get(17, 8);
        let mid = gpu.get(18, 8);
        let far = gpu.get(26, 8);
        assert!(near.a > 0.02 && near.a < 0.9, "near-aura alpha {near:?}");
        assert!(mid.a > 0.0, "mid-aura alpha {mid:?}");
        assert!(far.a < 0.02, "aura must decay far from the edge {far:?}");
        if near.a > 0.02 {
            assert!(
                ((near.r / near.a) - 1.0).abs() < 0.06,
                "aura must carry the authored tint: {near:?}"
            );
        }
        // Drop shadow: sharp silhouette displaced 6px down (softness 0
        // exercises the direct-blit branch); content covers its own base.
        let shadow = vec![fx(
            "shadow",
            EvaluatedEffectType::DropShadow {
                distance: 6.0,
                angle: 90.0,
                softness: 0.0,
                opacity: 100.0,
                color: Color::rgb(1.0, 0.0, 0.0),
            },
        )];
        let mut gpu2 = base.clone();
        let aura_handled = apply_layer_fx(&mut gpu2, 64.0, 64.0, &shadow, &ctx, true, true);
        assert!(aura_handled, "GPU chain must serve the shadow aura");
        let hidden = gpu2.get(8, 8);
        let cast = gpu2.get(8, 18);
        let clear = gpu2.get(8, 30);
        assert!(
            (hidden.a - 1.0).abs() < 0.03 && (hidden.r - 0.8).abs() < 0.03,
            "content must cover its own shadow base: {hidden:?}"
        );
        assert!(cast.a > 0.6 && cast.a < 0.9, "cast alpha {cast:?}");
        assert!(
            ((cast.r / cast.a) - 1.0).abs() < 0.06,
            "shadow must carry the authored tint: {cast:?}"
        );
        assert!(
            clear.a < 0.02,
            "no shadow beyond the offset region {clear:?}"
        );
    }

    #[test]
    fn gpu_point_batch_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        let fx = |id: &str, effect_type: EvaluatedEffectType| EvaluatedEffect {
            graph: None,
            id: id.to_string(),
            name: id.to_string(),
            enabled: true,
            effect_type,
        };
        let effects = vec![
            fx("invert", EvaluatedEffectType::Invert { amount: 60.0 }),
            fx("exposure", EvaluatedEffectType::Exposure { exposure: 1.5 }),
            fx("vibrance", EvaluatedEffectType::Vibrance { vibrance: 40.0 }),
            fx(
                "chroma",
                EvaluatedEffectType::ChromaKey {
                    key_color: Color::rgba(0.0, 1.0, 0.0, 1.0),
                    tolerance: 30.0,
                    feather: 10.0,
                },
            ),
            fx(
                "luma",
                EvaluatedEffectType::LumaKey {
                    threshold: 20.0,
                    feather: 10.0,
                },
            ),
            fx(
                "swap",
                EvaluatedEffectType::SwapColor {
                    from_color: Color::rgba(0.4, 0.2, 0.2, 1.0),
                    to_color: Color::rgba(0.2, 0.2, 0.8, 1.0),
                    tolerance: 30.0,
                    feather: 10.0,
                },
            ),
            fx(
                "vignette",
                EvaluatedEffectType::Vignette {
                    amount: 50.0,
                    softness: 50.0,
                },
            ),
            fx(
                "diffkey",
                EvaluatedEffectType::Stock {
                    plugin: StockPlugin::DifferenceKey,
                    params: vec![50.0, 15.0, 10.0],
                    colors: Vec::new(),
                },
            ),
            fx(
                "curves",
                EvaluatedEffectType::Stock {
                    plugin: StockPlugin::Curves,
                    params: vec![20.0, -10.0, 0.0, 15.0, -5.0],
                    colors: Vec::new(),
                },
            ),
            fx(
                "balance",
                EvaluatedEffectType::Stock {
                    plugin: StockPlugin::ColorBalance,
                    params: vec![12.0, -8.0, 5.0, -6.0, 10.0, -4.0, 8.0, -12.0, 6.0],
                    colors: Vec::new(),
                },
            ),
            fx(
                "wheels",
                EvaluatedEffectType::Stock {
                    plugin: StockPlugin::ColorWheels,
                    params: vec![10.0, -5.0, 8.0],
                    colors: Vec::new(),
                },
            ),
            fx(
                "leak",
                EvaluatedEffectType::Stock {
                    plugin: StockPlugin::LightLeak,
                    params: vec![40.0, -20.0, 15.0],
                    colors: Vec::new(),
                },
            ),
        ];
        let worst = gpu_parity_worst(&gpu_parity_base(), &effects);
        // Eight passes × u8 inter-pass rounding, steepened by key-ramp
        // slopes (luma/diffkey singles already reach ≈0.018): the per-pass
        // rounding invariant holds, the batch bar covers the cascade.
        assert!(
            worst < 0.03,
            "GPU point batch must match CPU within cascade rounding: {worst}"
        );
    }

    #[test]
    fn gpu_resample_batch_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        let fx = |id: &str, effect_type: EvaluatedEffectType| EvaluatedEffect {
            graph: None,
            id: id.to_string(),
            name: id.to_string(),
            enabled: true,
            effect_type,
        };
        let stock = |plugin: StockPlugin, params: Vec<f32>| EvaluatedEffect {
            graph: None,
            id: format!("fx_{plugin:?}"),
            name: format!("{plugin:?}"),
            enabled: true,
            effect_type: EvaluatedEffectType::Stock {
                plugin,
                params,
                colors: Vec::new(),
            },
        };
        let effects = vec![
            fx(
                "displace",
                EvaluatedEffectType::DisplacementMap {
                    max_horizontal: 6.0,
                    max_vertical: -5.0,
                    source_mode: 0.0,
                    channel_h: 4.0,
                    channel_v: 4.0,
                    map_scale: 1.0,
                    wrap: 0.0,
                    evolution: 0.0,
                },
            ),
            // Identity pins: wave part only, mesh path stays CPU.
            fx(
                "warp",
                EvaluatedEffectType::Warp {
                    amount: 30.0,
                    scale: 1.0,
                    cols: 4.0,
                    rows: 4.0,
                    pins: Vec::new(),
                },
            ),
            stock(StockPlugin::Wave, vec![12.0, 64.0, 90.0]),
            stock(StockPlugin::Ripple, vec![10.0, 48.0]),
            stock(StockPlugin::Twirl, vec![120.0, 40.0]),
            stock(StockPlugin::Bulge, vec![60.0, 40.0]),
            stock(StockPlugin::Spherize, vec![70.0, 40.0]),
            stock(StockPlugin::LensDistortion, vec![25.0, 100.0]),
            stock(StockPlugin::Mirror, vec![0.0, 50.0]),
            stock(StockPlugin::Repeat, vec![2.0, 2.0]),
            stock(StockPlugin::Offset, vec![25.0, 12.0]),
            stock(StockPlugin::Pixelate, vec![12.0]),
            stock(StockPlugin::Mosaic, vec![12.0, 6.0]),
        ];
        let worst = gpu_parity_worst(&gpu_parity_base(), &effects);
        assert!(
            worst < 0.02,
            "GPU resample batch must match CPU within u8 rounding: {worst}"
        );
    }

    #[test]
    fn gpu_merge_batch_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        let fx = |id: &str, effect_type: EvaluatedEffectType| EvaluatedEffect {
            graph: None,
            id: id.to_string(),
            name: id.to_string(),
            enabled: true,
            effect_type,
        };
        // Unsharp chain (radius within the compute apron). Bloom stays out:
        // it is chain-identity on both paths (spatial bloom owns the look
        // at the raster stage via apply_bloom/bloom_buffer).
        let effects = vec![fx(
            "sharpen",
            EvaluatedEffectType::Sharpen {
                amount: 80.0,
                radius: 2.0,
            },
        )];
        let worst = gpu_parity_worst(&gpu_parity_base(), &effects);
        assert!(
            worst < 0.03,
            "GPU merge batch must match CPU within cascade rounding: {worst}"
        );

        // Full spatial bloom stage (bright-pass + blur + screen).
        let mut cpu = gpu_parity_base();
        apply_bloom(&mut cpu, 60.0, 4.0);
        let mut gpu = gpu_parity_base();
        let bloomed = crate::buffer::bloom_buffer(&mut gpu, 60.0, 4.0);
        assert!(bloomed, "hardware bloom stage must engage");
        let mut worst = 0.0f32;
        for (c, g) in cpu.px.iter().zip(gpu.px.iter()) {
            for (cc, gg) in [c.r, c.g, c.b, c.a].into_iter().zip([g.r, g.g, g.b, g.a]) {
                worst = worst.max((cc - gg).abs());
            }
        }
        assert!(
            worst < 0.03,
            "GPU spatial bloom must match CPU within rounding: {worst}"
        );
    }

    #[test]
    fn gpu_stylize_batch_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        let stock = |plugin: StockPlugin, params: Vec<f32>| EvaluatedEffect {
            graph: None,
            id: format!("fx_{plugin:?}"),
            name: format!("{plugin:?}"),
            enabled: true,
            effect_type: EvaluatedEffectType::Stock {
                plugin,
                params,
                colors: Vec::new(),
            },
        };
        let effects = vec![
            stock(StockPlugin::ChromaticAberration, vec![8.0, 0.0]),
            // Fractional offsets lock the premultiplied-under-center-alpha
            // convention (integer offsets would pass by texel luck).
            stock(StockPlugin::RgbSplit, vec![10.0, 30.0]),
            stock(StockPlugin::Emboss, vec![60.0, 135.0]),
            // No edge/cartoon/halftone in chains: edge output sits on
            // posterize boundaries (speckle via u8 rounding) and halftone
            // dots flip on quantized gradients — both stay CPU by gate,
            // asserted singly below within their own bars.
        ];
        let worst = gpu_parity_worst(&gpu_parity_base(), &effects);
        assert!(
            worst < 0.02,
            "GPU stylize batch must match CPU within u8 rounding: {worst}"
        );
        for (plugin, params) in [
            (StockPlugin::EdgeDetect, vec![20.0, 0.0]),
            (StockPlugin::Cartoon, vec![4.0, 50.0]),
        ] {
            let single = vec![stock(plugin, params)];
            let w = gpu_parity_worst(&gpu_parity_base(), &single);
            assert!(
                w < 0.02,
                "GPU {plugin:?} must match CPU within u8 rounding: {w}"
            );
        }
        // Card 3D: true projective divide both sides (shared plan).
        let single = vec![stock(
            StockPlugin::Card3d,
            vec![15.0, 0.0, 300.0, 50.0, 50.0, 1.0],
        )];
        let w = gpu_parity_worst(&gpu_parity_base(), &single);
        assert!(w < 0.03, "GPU card 3d must match CPU within rounding: {w}");
    }

    #[test]
    fn gpu_new_effects_match_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        let fx = |id: &str, effect_type: EvaluatedEffectType| EvaluatedEffect {
            graph: None,
            id: id.to_string(),
            name: id.to_string(),
            enabled: true,
            effect_type,
        };
        // Oil painting alone (Kuwahara min-variance selection).
        let oil = vec![fx(
            "oil",
            EvaluatedEffectType::OilPaint {
                radius: 2.0,
                amount: 100.0,
            },
        )];
        let w = gpu_parity_worst(&gpu_parity_base(), &oil);
        // Min-variance selection flips between near-tied quadrants on
        // u8 noise; the error is bounded by the local mean spread
        // (measured 0.033 at image rims), not a twin bug.
        assert!(
            w < 0.04,
            "GPU oil must match CPU within selection rounding: {w}"
        );
        // No cel here: tone-band boundaries flip on u8-quantized
        // gradients (0.13 measured), so it stays CPU like halftone. Its
        // CPU kernel is covered by the raster unit tests.
    }

    #[test]
    fn gpu_projective_batch_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        let stock = |plugin: StockPlugin, params: Vec<f32>| EvaluatedEffect {
            graph: None,
            id: format!("fx_{plugin:?}"),
            name: format!("{plugin:?}"),
            enabled: true,
            effect_type: EvaluatedEffectType::Stock {
                plugin,
                params,
                colors: Vec::new(),
            },
        };
        // Corner pin through the shared homography plan, reframe zoom +
        // offset, liquify push + twirl: all pixel-space mirrors of the CPU
        // kernels (trig precision only, like the wave batch).
        for (plugin, params) in [
            (
                StockPlugin::CornerPin,
                vec![0.05, 0.02, 0.95, 0.0, 1.0, 1.0, 0.0, 0.98],
            ),
            (StockPlugin::Reframe, vec![150.0, 10.0, -5.0]),
            (StockPlugin::Liquify, vec![10.0, -10.0, 60.0, 40.0, 30.0]),
        ] {
            let single = vec![stock(plugin, params)];
            let w = gpu_parity_worst(&gpu_parity_base(), &single);
            assert!(
                w < 0.03,
                "GPU {plugin:?} must match CPU within rounding: {w}"
            );
        }
        // Degenerate quad stays on the exact CPU path (Declined, not wrong).
        let degenerate = vec![stock(
            StockPlugin::CornerPin,
            vec![0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5],
        )];
        let mut cpu = gpu_parity_base();
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 64.0,
            res_h: 64.0,
            duration_s: 0.0,
            playing: false,
        };
        apply_layer_fx(&mut cpu, 64.0, 64.0, &degenerate, &ctx, false, true);
        let mut gpu = gpu_parity_base();
        apply_layer_fx(&mut gpu, 64.0, 64.0, &degenerate, &ctx, true, true);
        let mut worst = 0.0f32;
        for (c, g) in cpu.px.iter().zip(gpu.px.iter()) {
            for (cc, gg) in [c.r, c.g, c.b, c.a].into_iter().zip([g.r, g.g, g.b, g.a]) {
                worst = worst.max((cc - gg).abs());
            }
        }
        assert!(
            worst < 1e-5,
            "degenerate corner pin must fall back to CPU exactly: {worst}"
        );
    }

    #[test]
    fn gpu_multistage_batch_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 64.0,
            res_h: 64.0,
            duration_s: 0.0,
            playing: false,
        };
        let stock = |plugin: StockPlugin, params: Vec<f32>, colors: Vec<Color>| EvaluatedEffect {
            graph: None,
            id: format!("fx_{plugin:?}"),
            name: format!("{plugin:?}"),
            enabled: true,
            effect_type: EvaluatedEffectType::Stock {
                plugin,
                params,
                colors,
            },
        };
        // Stock Long Shadow (march → blur → under) runs 3 u8 stages;
        // the bar covers the cascade like the merge batch.
        let shadow_cols = vec![
            Color::rgba(0.0, 0.0, 0.0, 0.8),
            Color::rgba(0.1, 0.1, 0.4, 0.0),
        ];
        for (plugin, params, colors) in [
            (
                StockPlugin::LongShadow,
                vec![135.0, 40.0, 24.0, 60.0, 85.0, 2.0, 0.0, 0.0, 100.0, 1.0],
                shadow_cols.clone(),
            ),
            (
                StockPlugin::LongShadow,
                vec![90.0, 24.0, 16.0, 40.0, 90.0, 0.0, 0.0, 1.0, 100.0, 2.0],
                shadow_cols.clone(),
            ),
            (
                StockPlugin::LongShadow,
                vec![45.0, 32.0, 20.0, 70.0, 100.0, 1.5, 5.0, 2.0, 90.0, 1.0],
                shadow_cols.clone(),
            ),
        ] {
            let single = vec![stock(plugin, params, colors)];
            // Delivered pixels are u8 on both paths (the GPU chain
            // round-trips RGBA8 per stage): compare in that space so
            // the bar measures delivered error, not float-vs-u8 noise
            // amplified over three cascaded stages.
            let mut cpu = gpu_parity_base();
            apply_layer_fx(&mut cpu, 64.0, 64.0, &single, &ctx, false, true);
            let cpu = crate::buffer::floatbuf_from_straight_rgba8(cpu.w, cpu.h, &cpu.to_rgba8());
            let mut gpu = gpu_parity_base();
            apply_layer_fx(&mut gpu, 64.0, 64.0, &single, &ctx, true, true);
            let mut w = 0.0f32;
            for (c, g) in cpu.px.iter().zip(gpu.px.iter()) {
                for (cc, gg) in [c.r, c.g, c.b, c.a].into_iter().zip([g.r, g.g, g.b, g.a]) {
                    w = w.max((cc - gg).abs());
                }
            }
            assert!(
                w < 0.04,
                "GPU {plugin:?} must match CPU within cascade rounding: {w}"
            );
        }
        // Wide blur radii decline to the exact CPU path (compute apron).
        let ctx = RasterFx {
            time_s: 0.0,
            frame: 0,
            res_w: 64.0,
            res_h: 64.0,
            duration_s: 0.0,
            playing: false,
        };
        for (plugin, params) in [(
            StockPlugin::LongShadow,
            vec![135.0, 40.0, 24.0, 60.0, 85.0, 24.0, 0.0, 0.0, 100.0, 1.0],
        )] {
            let single = vec![stock(plugin, params, Vec::new())];
            let mut cpu = gpu_parity_base();
            apply_layer_fx(&mut cpu, 64.0, 64.0, &single, &ctx, false, true);
            let mut gpu = gpu_parity_base();
            apply_layer_fx(&mut gpu, 64.0, 64.0, &single, &ctx, true, true);
            let mut worst = 0.0f32;
            for (c, g) in cpu.px.iter().zip(gpu.px.iter()) {
                for (cc, gg) in [c.r, c.g, c.b, c.a].into_iter().zip([g.r, g.g, g.b, g.a]) {
                    worst = worst.max((cc - gg).abs());
                }
            }
            assert!(
                worst < 1e-5,
                "{plugin:?} wide radius must fall back to CPU exactly: {worst}"
            );
        }
    }

    #[test]
    fn gpu_light_batch_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        let stock = |plugin: StockPlugin, params: Vec<f32>, colors: Vec<Color>| EvaluatedEffect {
            graph: None,
            id: format!("fx_{plugin:?}"),
            name: format!("{plugin:?}"),
            enabled: true,
            effect_type: EvaluatedEffectType::Stock {
                plugin,
                params,
                colors,
            },
        };
        // Analytic/additive light effects: single-pass float throughout,
        // magnitude-proportional composites, smooth masks — u8 rounding
        // stays sub-LSB (the documented no-normalization contract).
        let tint = vec![Color::rgba(1.0, 0.9, 0.7, 1.0)];
        for (plugin, params, colors) in [
            (StockPlugin::Halo, vec![50.0, 35.0, 40.0], Vec::new()),
            (StockPlugin::Streaks, vec![60.0, 80.0, 0.0], Vec::new()),
            (
                StockPlugin::LightRays,
                vec![
                    50.0, 80.0, 90.0, 55.0, 12.0, 60.0, 96.0, 80.0, 24.0, 1.0, 0.0, 80.0,
                ],
                tint.clone(),
            ),
            (
                StockPlugin::LightRays,
                vec![
                    70.0, 120.0, 45.0, 40.0, 20.0, 70.0, 90.0, 100.0, 32.0, 1.0, 1.0, 90.0,
                ],
                tint.clone(),
            ),
            (
                StockPlugin::GodRays,
                vec![
                    50.0, 60.0, 96.0, 50.0, 35.0, 55.0, 12.0, 40.0, 80.0, 32.0, 1.0, 30.0,
                ],
                tint.clone(),
            ),
            (
                StockPlugin::LensFlare,
                vec![
                    60.0, 30.0, 4.0, 50.0, 50.0, 60.0, 55.0, 40.0, 45.0, 1.5, 0.0, 0.0,
                ],
                tint.clone(),
            ),
            // Hotspot only (no ghosts/halo/streak): isolates the hot
            // spot + gate + tint path.
            (
                StockPlugin::LensFlare,
                vec![
                    80.0, 50.0, 0.0, 50.0, 50.0, 0.0, 55.0, 0.0, 0.0, 0.0, 0.0, 0.0,
                ],
                tint.clone(),
            ),
            // Halo only (no ghosts, no streak): isolates the halo ring.
            (
                StockPlugin::LensFlare,
                vec![
                    80.0, 50.0, 0.0, 50.0, 50.0, 0.0, 55.0, 60.0, 70.0, 0.0, 0.0, 0.0,
                ],
                tint.clone(),
            ),
            // Threshold 0 forces the heat gate fully open on both paths,
            // isolating ghost/halo/streak geometry from gate sampling.
            (
                StockPlugin::LensFlare,
                vec![
                    80.0, 50.0, 6.0, 30.0, 70.0, 0.0, 60.0, 50.0, 60.0, 2.0, 0.0, 0.0,
                ],
                tint.clone(),
            ),
            (
                StockPlugin::LensFlare,
                vec![
                    80.0, 50.0, 6.0, 30.0, 70.0, 45.0, 60.0, 50.0, 60.0, 2.0, 60.0, 40.0,
                ],
                tint.clone(),
            ),
        ] {
            let single = vec![stock(plugin, params, colors)];
            let w = gpu_parity_worst(&gpu_parity_base(), &single);
            assert!(
                w < 0.04,
                "GPU {plugin:?} must match CPU within cascade rounding: {w}"
            );
        }
    }

    #[test]
    fn gpu_generator_batch_matches_cpu_within_tolerance() {
        use compositor::{EvaluatedEffect, EvaluatedEffectType};
        if !crate::buffer::gpu_accelerated() {
            return;
        }
        let gen = |plugin: StockPlugin, params: Vec<f32>, colors: Vec<Color>| EvaluatedEffect {
            graph: None,
            id: format!("fx_{plugin:?}"),
            name: format!("{plugin:?}"),
            enabled: true,
            effect_type: EvaluatedEffectType::Stock {
                plugin,
                params,
                colors,
            },
        };
        // Generators overwrite the buffer (order-independent), so assert
        // each singly; this also exercises uniform color slots with
        // explicit colors instead of descriptor defaults.
        for (plugin, params, colors) in [
            (
                StockPlugin::Solid,
                vec![80.0],
                vec![Color::rgba(0.2, 0.5, 0.9, 1.0)],
            ),
            (
                StockPlugin::GridGen,
                vec![16.0, 2.0, 90.0],
                vec![Color::rgba(1.0, 0.8, 0.2, 1.0)],
            ),
            (
                StockPlugin::Shapes,
                vec![0.0, 50.0, 20.0, 100.0],
                vec![Color::rgba(0.3, 0.9, 0.4, 1.0)],
            ),
            (
                StockPlugin::Shapes,
                vec![1.0, 60.0, 0.0, 100.0],
                vec![Color::rgba(0.9, 0.2, 0.2, 1.0)],
            ),
            (
                StockPlugin::Shapes,
                vec![2.0, 70.0, 30.0, 100.0],
                vec![Color::rgba(0.9, 0.9, 0.2, 1.0)],
            ),
        ] {
            let single = vec![gen(plugin, params, colors)];
            let w = gpu_parity_worst(&gpu_parity_base(), &single);
            assert!(
                w < 0.02,
                "GPU {plugin:?} must match CPU within u8 rounding: {w}"
            );
        }
    }
}
