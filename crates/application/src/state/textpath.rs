// Split from state.rs (Phase 3): EditorState impl part.
use super::*;

impl EditorState {
    // --- Auto-trace + Create Masks From Text ------------------------------
    //
    // After Effects parity: Layer > Auto-trace converts a channel into
    // Bézier masks (current frame or work-area keyframes, same layer or a
    // new solid); Layer > Create Masks From Text rasterizes the text and
    // traces it (holes become Subtract masks).

    /// Evaluate the active composition at an explicit timecode.
    pub(super) fn evaluate_at(&self, tc: &TimeCode) -> Result<compositor::EvaluatedStack, String> {
        let graph = SceneGraph::from_project(&self.project, &self.active_comp_id)
            .map_err(|e| format!("Scene graph error: {e:?}"))?;
        Ok(self.evaluator.evaluate(&graph, tc))
    }

    /// Decode an image asset for tracing (native resolution; the tracer
    /// downsamples internally and scales contours back up).
    pub(super) fn decoded_image_native(
        &self,
        asset_id: &str,
    ) -> Option<std::sync::Arc<image::RgbaImage>> {
        let asset = self.project.get_asset(asset_id)?;
        Some(std::sync::Arc::new(
            image::open(&asset.path).ok()?.to_rgba8(),
        ))
    }

    /// Build the 0..1 trace field for an evaluated layer's local content.
    pub(super) fn trace_field_for(
        &self,
        layer: &compositor::EvaluatedLayer,
        comp_w: f32,
        comp_h: f32,
        channel: project::TraceChannel,
    ) -> Option<(Vec<f32>, u32, u32, Vec2)> {
        use crate::raster::layer::{layer_base_dims, path_frame, raster_layer_content};
        let mut assets = std::collections::HashMap::new();
        if let LayerSource::Image { asset_id } = &layer.source {
            assets.insert(asset_id.clone(), self.decoded_image_native(asset_id)?);
        }
        let (base_w, base_h) = layer_base_dims(layer, comp_w, comp_h, &assets);
        let content = raster_layer_content(layer, base_w, base_h, &assets)?;
        // Content origin in layer-local coords (path shapes are framed).
        let (ox, oy) = match &layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Path { path_data, .. },
            } => {
                let (o, _, _) = path_frame(path_data);
                (o.x, o.y)
            }
            _ => (0.0, 0.0),
        };
        let mut field = Vec::with_capacity((content.w * content.h) as usize);
        for p in &content.px {
            let a = p.a.max(1e-6);
            field.push(match channel {
                project::TraceChannel::Alpha => p.a,
                project::TraceChannel::Luminance => {
                    ((0.299 * p.r + 0.587 * p.g + 0.114 * p.b) / a).clamp(0.0, 1.0)
                }
                project::TraceChannel::Red => (p.r / a).clamp(0.0, 1.0),
                project::TraceChannel::Green => (p.g / a).clamp(0.0, 1.0),
                project::TraceChannel::Blue => (p.b / a).clamp(0.0, 1.0),
            });
        }
        Some((field, content.w, content.h, Vec2::new(ox, oy)))
    }

    /// Downsample a field past the pixel budget, returning the field, its
    /// size, and the upsample factor for traced points.
    pub(super) fn fit_trace_budget(field: Vec<f32>, w: u32, h: u32) -> (Vec<f32>, u32, u32, f32) {
        const BUDGET: u64 = 1_500_000;
        let (mut field, mut w, mut h, mut up) = (field, w, h, 1.0f32);
        while (w as u64) * (h as u64) > BUDGET && w > 32 && h > 32 {
            let (nw, nh) = (w / 2, h / 2);
            let mut small = vec![0.0f32; (nw * nh) as usize];
            for y in 0..nh {
                for x in 0..nw {
                    let mut sum = 0.0f32;
                    for oy in 0..2 {
                        for ox in 0..2 {
                            sum += field[((y * 2 + oy) * w + x * 2 + ox) as usize];
                        }
                    }
                    small[(y * nw + x) as usize] = sum * 0.25;
                }
            }
            field = small;
            (w, h) = (nw, nh);
            up *= 2.0;
        }
        (field, w, h, up)
    }

    /// Trace one frame's content into mask-local paths (origin applied,
    /// budget-scaled back up).
    pub(super) fn trace_frame_paths(
        &self,
        layer: &compositor::EvaluatedLayer,
        comp_w: f32,
        comp_h: f32,
        opts: &AutoTraceOptions,
    ) -> Option<Vec<(Path, bool)>> {
        let (field, w, h, origin) = self.trace_field_for(layer, comp_w, comp_h, opts.channel)?;
        let (field, w, h, up) = Self::fit_trace_budget(field, w, h);
        let contours = project::trace::trace_field(w, h, &field, opts);
        let mut out = Vec::with_capacity(contours.len());
        for c in contours {
            let mut path = c.to_path();
            for pt in path.points.iter_mut() {
                pt.pos = (pt.pos * up) + origin;
            }
            out.push((path, c.is_hole));
        }
        Some(out)
    }

    /// Auto-trace a layer's channel into masks (Layer > Auto-trace).
    /// Returns the created mask ids (islands as Add, holes as Subtract).
    pub fn auto_trace_masks(
        &mut self,
        layer_id: &str,
        opts: &AutoTraceOptions,
    ) -> Result<Vec<String>, String> {
        let frame_rate: f64;
        let comp_w: f32;
        let comp_h: f32;
        let frames: Vec<TimeCode> = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            frame_rate = comp.frame_rate;
            comp_w = comp.width as f32;
            comp_h = comp.height as f32;
            match opts.range {
                TraceRange::CurrentFrame => vec![self.clock.timecode()],
                TraceRange::WorkArea => {
                    let (a, b) = (
                        self.clock.work_area_in().frames(),
                        self.clock.work_area_out().frames(),
                    );
                    let (lo, hi) = (a.min(b), a.max(b));
                    // Cap: a full shot at 30fps would bury the project.
                    const MAX_TRACE_FRAMES: i64 = 120;
                    (lo..=hi.min(lo + MAX_TRACE_FRAMES - 1))
                        .map(|f| TimeCode::from_frames(f, frame_rate))
                        .collect()
                }
            }
        };
        if frames.is_empty() {
            return Err("Empty trace range".to_string());
        }
        // Trace every frame first (read-only).
        let mut per_frame: Vec<Vec<(Path, bool)>> = Vec::with_capacity(frames.len());
        for tc in &frames {
            let stack = self.evaluate_at(tc)?;
            let layer = stack
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?
                .clone();
            let paths = self
                .trace_frame_paths(&layer, comp_w, comp_h, opts)
                .unwrap_or_default();
            per_frame.push(paths);
        }
        if per_frame.iter().all(|p| p.is_empty()) {
            return Err("Auto-trace found no edges (try a lower Threshold)".to_string());
        }
        // Target layer: same layer, or a fresh solid sized to the content.
        let target_id = if opts.apply_to_new_layer {
            let (src_transform, (w, h)) = {
                let stack = self.evaluate_at(&frames[0])?;
                let layer = stack
                    .get_layer(layer_id)
                    .ok_or_else(|| format!("Layer {layer_id} not found"))?
                    .clone();
                let mut assets = std::collections::HashMap::new();
                if let LayerSource::Image { asset_id } = &layer.source {
                    if let Some(img) = self.decoded_image_native(asset_id) {
                        assets.insert(asset_id.clone(), img);
                    }
                }
                let (bw, bh) =
                    crate::raster::layer::layer_base_dims(&layer, comp_w, comp_h, &assets);
                let src_transform = self
                    .active_composition()
                    .and_then(|c| c.get_layer(layer_id))
                    .map(|l| l.transform.clone())
                    .unwrap_or_default();
                (src_transform, (bw.ceil().max(8.0), bh.ceil().max(8.0)))
            };
            self.checkpoint();
            let comp = self
                .active_composition_mut()
                .ok_or_else(|| "No active composition".to_string())?;
            let mut counter = comp.layers.len() + 1;
            let mut id = format!("layer_traced_{counter}");
            while comp.get_layer(&id).is_some() {
                counter += 1;
                id = format!("layer_traced_{counter}");
            }
            let tc0 = TimeCode::zero(frame_rate);
            let dur = comp.duration;
            let mut solid = Layer::solid(
                &id,
                "Traced Masks",
                Color::WHITE,
                w as u32,
                h as u32,
                tc0,
                dur,
            );
            // Match the source transform so traced coords line up.
            solid.transform = src_transform;
            comp.insert_layer(0, solid)
                .map_err(|e| format!("Cannot add layer: {e:?}"))?;
            id
        } else {
            layer_id.to_string()
        };
        // Create one mask per first-frame contour; keyframe the rest when
        // the topology matches (count + hole flags), else hold.
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(&target_id)
            .ok_or_else(|| format!("Layer {target_id} not found"))?;
        let first = &per_frame[0];
        let mut ids = Vec::with_capacity(first.len());
        for (i, (path, is_hole)) in first.iter().enumerate() {
            let id = next_mask_id(layer);
            let name = format!("Trace {}", i + 1);
            let mut mask = Mask::with_path(&id, name, path.clone());
            if *is_hole {
                mask.mode = project::MaskMode::Subtract;
            }
            if frames.len() > 1 {
                mask.path.set_animated(true);
                for (tc, frame_paths) in frames.iter().zip(per_frame.iter()) {
                    let same_shape = frame_paths.len() == first.len()
                        && frame_paths
                            .iter()
                            .zip(first.iter())
                            .all(|((_, h1), (_, h2))| h1 == h2);
                    // Index-matched keyframes while the topology holds;
                    // frames with different topology simply hold.
                    if same_shape {
                        if let Some((fp, _)) = frame_paths.get(i) {
                            mask.path.add_keyframe(Keyframe::new(*tc, fp.clone()));
                        }
                    }
                }
                // Guarantee the playhead frame holds.
                if !mask.path.has_keyframe_at(&frames[0]) {
                    mask.path
                        .add_keyframe(Keyframe::new(frames[0], path.clone()));
                }
            } else {
                mask.path.set_animated(true);
                mask.path
                    .add_keyframe(Keyframe::new(frames[0], path.clone()));
            }
            ids.push(id.clone());
            layer.masks.push(mask);
        }
        Ok(ids)
    }

    /// Create masks from a text layer's characters (Layer > Create Masks
    /// From Text): the text is rasterized, auto-traced, and the outlines
    /// land as masks on a new solid (compound characters get Subtract
    /// holes). The text layer itself is hidden, like AE's Video switch.
    /// Returns `(solid_id, mask_ids)`.
    pub fn create_masks_from_text(
        &mut self,
        layer_id: &str,
    ) -> Result<(String, Vec<String>), String> {
        let current_tc = self.clock.timecode();
        let frame_rate: f64;
        let comp_w: f32;
        let comp_h: f32;
        let (src_transform, src_name, base_w, base_h, traced): (
            project::Transform,
            String,
            f32,
            f32,
            Vec<(Path, bool)>,
        ) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            frame_rate = comp.frame_rate;
            comp_w = comp.width as f32;
            comp_h = comp.height as f32;
            let src = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            if !matches!(&src.source, LayerSource::Text { .. }) {
                return Err(format!("Layer {layer_id} is not a text layer"));
            }
            let stack = self.evaluate_at(&current_tc)?;
            let elayer = stack
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?
                .clone();
            let assets = std::collections::HashMap::new();
            let (bw, bh) = crate::raster::layer::layer_base_dims(&elayer, comp_w, comp_h, &assets);
            // Text needs a lower threshold to keep soft glyph edges.
            let opts = AutoTraceOptions {
                threshold_pct: 20.0,
                min_area_px: 4.0,
                tolerance_px: 0.75,
                ..Default::default()
            };
            let traced = self
                .trace_frame_paths(&elayer, comp_w, comp_h, &opts)
                .unwrap_or_default();
            (src.transform.clone(), src.name.clone(), bw, bh, traced)
        };
        if traced.is_empty() {
            return Err("Text has no traceable outlines".to_string());
        }
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        // Hide the source text (AE turns its Video switch off).
        if let Some(src) = comp.get_layer_mut(layer_id) {
            src.visible = false;
        }
        let mut counter = comp.layers.len() + 1;
        let mut solid_id = format!("layer_text_masks_{counter}");
        while comp.get_layer(&solid_id).is_some() {
            counter += 1;
            solid_id = format!("layer_text_masks_{counter}");
        }
        let (w, h) = (base_w.ceil().max(8.0) as u32, base_h.ceil().max(8.0) as u32);
        let mut solid = Layer::solid(
            &solid_id,
            format!("{src_name} Masks"),
            Color::WHITE,
            w,
            h,
            TimeCode::zero(frame_rate),
            comp.duration,
        );
        solid.transform = src_transform;
        comp.insert_layer(0, solid)
            .map_err(|e| format!("Cannot add layer: {e:?}"))?;
        let layer = comp
            .get_layer_mut(&solid_id)
            .ok_or_else(|| "Layer vanished".to_string())?;
        let mut ids = Vec::with_capacity(traced.len());
        for (i, (path, is_hole)) in traced.iter().enumerate() {
            let id = next_mask_id(layer);
            let mut mask = Mask::with_path(&id, format!("Char {}", i + 1), path.clone());
            if *is_hole {
                mask.mode = project::MaskMode::Subtract;
            }
            mask.path.set_animated(true);
            mask.path
                .add_keyframe(Keyframe::new(current_tc, path.clone()));
            ids.push(id.clone());
            layer.masks.push(mask);
        }
        self.selected_layer_id = Some(solid_id.clone());
        Ok((solid_id, ids))
    }

    /// Clear a text layer's baseline path (straight layout resumes).
    pub fn clear_text_path(&mut self, layer_id: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { text_path, .. } => {
                *text_path = None;
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Append a point to a text layer's baseline path (pen integration).
    pub fn append_text_path_point(&mut self, layer_id: &str, pos: Vec2) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { text_path, .. } => {
                let path = text_path.get_or_insert_with(Path::new);
                path.line_to(pos);
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Nudge an effect parameter on a specified layer.
    pub fn nudge_layer_effect_param(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        param_name: &str,
        delta: f32,
    ) -> Result<(), String> {
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;

        let effect = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;

        // Declared range when known (bipolar stock params like Color
        // Balance reach their negatives); legacy zero floor otherwise.
        // Resolved before the property borrow below.
        let range = effect.param_range(param_name);
        if let Some(prop) = effect.get_param_property_mut(param_name) {
            let current = if prop.is_animated() {
                prop.evaluate_at(&current_tc)
            } else {
                prop.value
            };
            let (lo, hi) = range.unwrap_or((0.0, f32::INFINITY));
            let new_val = (current + delta).clamp(lo, hi);
            prop.set_value(new_val);
            if prop.is_animated() {
                prop.add_keyframe(Keyframe::new(current_tc, new_val));
            }
            Ok(())
        } else if effect.nudge_param(param_name, delta) {
            Ok(())
        } else {
            Err(format!(
                "Parameter {param_name} not found on effect {effect_id}"
            ))
        }
    }

    /// Nudge an effect parameter on the currently selected layer.
    pub fn nudge_effect_param(
        &mut self,
        effect_id: &str,
        param_name: &str,
        delta: f32,
    ) -> Result<(), String> {
        let selected_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;
        self.nudge_layer_effect_param(&selected_id, effect_id, param_name, delta)
    }

    /// Set custom GLSL shader code on the selected layer.
    pub fn set_glsl_code(&mut self, effect_id: &str, code: String) -> Result<(), String> {
        self.checkpoint();
        let selected_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;

        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(&selected_id)
            .ok_or_else(|| format!("Layer {selected_id} not found"))?;

        let effect = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        if let project::EffectType::GlslShader { code: c, .. } = &mut effect.effect_type {
            *c = code;
            Ok(())
        } else {
            Err(format!("Effect {effect_id} is not a GlslShader"))
        }
    }

    /// Set chroma key color on the selected layer.
    pub fn set_chroma_key_color(
        &mut self,
        effect_id: &str,
        key_color: Color,
    ) -> Result<(), String> {
        self.checkpoint();
        let selected_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;

        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(&selected_id)
            .ok_or_else(|| format!("Layer {selected_id} not found"))?;

        let effect = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        if let project::EffectType::ChromaKey { key_color: kc, .. } = &mut effect.effect_type {
            kc.set_value(key_color);
            if kc.is_animated() {
                kc.add_keyframe(Keyframe::new(current_tc, key_color));
            }
            Ok(())
        } else {
            Err(format!("Effect {effect_id} is not ChromaKey"))
        }
    }

    /// Set tint colors on the selected layer's tint effect.
    pub fn set_tint_colors(
        &mut self,
        effect_id: &str,
        map_black: Option<Color>,
        map_white: Option<Color>,
    ) -> Result<(), String> {
        self.checkpoint();
        let selected_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;

        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(&selected_id)
            .ok_or_else(|| format!("Layer {selected_id} not found"))?;

        let effect = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        if let project::EffectType::Tint {
            map_black: mb,
            map_white: mw,
            ..
        } = &mut effect.effect_type
        {
            if let Some(c) = map_black {
                mb.set_value(c);
                if mb.is_animated() {
                    mb.add_keyframe(Keyframe::new(current_tc, c));
                }
            }
            if let Some(c) = map_white {
                mw.set_value(c);
                if mw.is_animated() {
                    mw.add_keyframe(Keyframe::new(current_tc, c));
                }
            }
            Ok(())
        } else {
            Err(format!("Effect {effect_id} is not Tint"))
        }
    }

    /// Set drop shadow color on the selected layer's drop shadow effect.
    pub fn set_drop_shadow_color(&mut self, effect_id: &str, color: Color) -> Result<(), String> {
        self.checkpoint();
        let selected_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;

        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(&selected_id)
            .ok_or_else(|| format!("Layer {selected_id} not found"))?;

        let effect = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        if let project::EffectType::DropShadow { color: c, .. } = &mut effect.effect_type {
            c.set_value(color);
            if c.is_animated() {
                c.add_keyframe(Keyframe::new(current_tc, color));
            }
            Ok(())
        } else {
            Err(format!("Effect {effect_id} is not DropShadow"))
        }
    }

    /// Toggle noise monochrome on the selected layer.
    pub fn toggle_noise_monochrome(&mut self, effect_id: &str) -> Result<(), String> {
        self.checkpoint();
        let selected_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;

        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(&selected_id)
            .ok_or_else(|| format!("Layer {selected_id} not found"))?;

        let effect = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        if let project::EffectType::NoiseGenerator { monochrome, .. } = &mut effect.effect_type {
            let next = !monochrome.value;
            monochrome.set_value(next);
            Ok(())
        } else {
            Err(format!("Effect {effect_id} is not NoiseGenerator"))
        }
    }

    /// Nudge position on the specified layer.
    pub fn nudge_layer_position(&mut self, layer_id: &str, dx: f32, dy: f32) {
        let delta = Vec2::new(dx, dy);
        let current_tc = self.clock.timecode();
        let comp = match self.active_composition_mut() {
            Some(c) => c,
            None => return,
        };
        if let Some(layer) = comp.get_layer_mut(layer_id) {
            let current = if layer.transform.position.is_animated() {
                layer.transform.position.evaluate_at(&current_tc)
            } else {
                layer.transform.position.value
            };
            let new_val = current + delta;
            layer.transform.position.set_value(new_val);
            if layer.transform.position.is_animated() {
                layer
                    .transform
                    .position
                    .add_keyframe(Keyframe::new(current_tc, new_val));
            }
        }
    }

    /// Nudge position of the selected layer by `(dx, dy)`.
    pub fn nudge_position(&mut self, dx: f32, dy: f32) {
        if let Some(id) = self.selected_layer_id.clone() {
            self.nudge_layer_position(&id, dx, dy);
        }
    }

    /// Nudge anchor point on the specified layer.
    pub fn nudge_layer_anchor(&mut self, layer_id: &str, dx: f32, dy: f32) {
        let delta = Vec2::new(dx, dy);
        let current_tc = self.clock.timecode();
        let comp = match self.active_composition_mut() {
            Some(c) => c,
            None => return,
        };
        if let Some(layer) = comp.get_layer_mut(layer_id) {
            let current = if layer.transform.anchor_point.is_animated() {
                layer.transform.anchor_point.evaluate_at(&current_tc)
            } else {
                layer.transform.anchor_point.value
            };
            let new_val = current + delta;
            layer.transform.anchor_point.set_value(new_val);
            if layer.transform.anchor_point.is_animated() {
                layer
                    .transform
                    .anchor_point
                    .add_keyframe(Keyframe::new(current_tc, new_val));
            }
        }
    }

    /// Nudge anchor point of the selected layer by `(dx, dy)`.
    pub fn nudge_anchor(&mut self, dx: f32, dy: f32) {
        if let Some(id) = self.selected_layer_id.clone() {
            self.nudge_layer_anchor(&id, dx, dy);
        }
    }

    /// Nudge scale on the specified layer.
    pub fn nudge_layer_scale(&mut self, layer_id: &str, dx: f32, dy: f32) {
        let current_tc = self.clock.timecode();
        let comp = match self.active_composition_mut() {
            Some(c) => c,
            None => return,
        };
        if let Some(layer) = comp.get_layer_mut(layer_id) {
            let current = if layer.transform.scale.is_animated() {
                layer.transform.scale.evaluate_at(&current_tc)
            } else {
                layer.transform.scale.value
            };
            // Uniform mode (default): both axes move together as one value.
            let delta = if layer.transform.scale_uniform {
                Vec2::new(dx + dy, dx + dy)
            } else {
                Vec2::new(dx, dy)
            };
            let new_val = current + delta;
            layer.transform.scale.set_value(new_val);
            if layer.transform.scale.is_animated() {
                layer
                    .transform
                    .scale
                    .add_keyframe(Keyframe::new(current_tc, new_val));
            }
        }
    }

    /// Toggle uniform vs. separate-dimensions scale editing on a layer.
    pub fn toggle_layer_scale_link(&mut self, layer_id: &str) {
        let current_tc = self.clock.timecode();
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                let next = !layer.transform.scale_uniform;
                layer.transform.set_scale_uniform(next);
                if layer.transform.scale.is_animated() {
                    let v = layer.transform.scale.evaluate_at(&current_tc);
                    let snapped = if next { Vec2::new(v.x, v.x) } else { v };
                    layer.transform.scale.set_value(snapped);
                    layer
                        .transform
                        .scale
                        .add_keyframe(Keyframe::new(current_tc, snapped));
                }
            }
        }
    }

    /// Toggle uniform scale editing on the selected layer.
    pub fn toggle_selected_scale_link(&mut self) {
        if let Some(id) = self.selected_layer_id.clone() {
            self.toggle_layer_scale_link(&id);
        }
    }

    /// Read the current raw numeric value behind a scrub key (for keyboard
    /// entry prefill). Mirrors [`Self::set_scrub_value`]; `None` for unknown
    /// keys or missing selection.
    pub fn scrub_current_value(&self, key: &str) -> Option<f32> {
        let current_tc = self.clock.timecode();
        let comp = self.active_composition()?;
        let lid = self.selected_layer_id.as_deref()?;
        let layer = comp.get_layer(lid)?;
        let eval_or = |p: &Property<f32>| {
            if p.is_animated() {
                p.evaluate_at(&current_tc)
            } else {
                p.value
            }
        };
        let eval_or_vec = |p: &Property<Vec2>| {
            if p.is_animated() {
                p.evaluate_at(&current_tc)
            } else {
                p.value
            }
        };
        match key {
            "pos_x" => Some(eval_or_vec(&layer.transform.position).x),
            "pos_y" => Some(eval_or_vec(&layer.transform.position).y),
            "anchor_x" => Some(eval_or_vec(&layer.transform.anchor_point).x),
            "anchor_y" => Some(eval_or_vec(&layer.transform.anchor_point).y),
            "scale_x" | "scale_u" => Some(eval_or_vec(&layer.transform.scale).x),
            "scale_y" => Some(eval_or_vec(&layer.transform.scale).y),
            "rotation" => Some(eval_or(&layer.transform.rotation)),
            "pos_z" => Some(eval_or(&layer.transform.position_z)),
            "anchor_z" => Some(eval_or(&layer.transform.anchor_z)),
            "rot_x" => Some(eval_or(&layer.transform.rotation_x)),
            "rot_y" => Some(eval_or(&layer.transform.rotation_y)),
            "opacity" => Some(eval_or(&layer.opacity)),
            "font_size" => match &layer.source {
                LayerSource::Text { font_size, .. } => Some(eval_or(font_size)),
                _ => None,
            },
            "font_weight" | "text_weight" => match &layer.source {
                LayerSource::Text { weight, .. } => Some(*weight as f32),
                _ => None,
            },
            _ if key.split(':').next().unwrap_or(key).starts_with("text_") => match &layer.source {
                LayerSource::Text {
                    tracking,
                    leading,
                    stroke_width,
                    baseline_shift,
                    box_width,
                    box_height,
                    ..
                } => {
                    let prop = match key.split(':').next().unwrap_or(key) {
                        "text_tracking" => tracking,
                        "text_leading" => leading,
                        "text_stroke_w" => stroke_width,
                        "text_baseline" => baseline_shift,
                        "text_box_h" => box_height,
                        _ => box_width,
                    };
                    Some(eval_or(prop))
                }
                _ => None,
            },
            "solid_w" => match &layer.source {
                LayerSource::Solid { width, .. } => Some(*width as f32),
                _ => None,
            },
            "solid_h" => match &layer.source {
                LayerSource::Solid { height, .. } => Some(*height as f32),
                _ => None,
            },
            "rect_w" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Rectangle { width, .. },
                } => Some(width.value),
                _ => None,
            },
            "rect_h" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Rectangle { height, .. },
                } => Some(height.value),
                _ => None,
            },
            "rect_cr" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Rectangle { corner_radius, .. },
                } => Some(corner_radius.value),
                _ => None,
            },
            "ellipse_rx" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Ellipse { radius_x, .. },
                } => Some(radius_x.value),
                _ => None,
            },
            "ellipse_ry" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Ellipse { radius_y, .. },
                } => Some(radius_y.value),
                _ => None,
            },
            // Ellipse Size row edits diameters (radii × 2).
            "ellipse_sw" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Ellipse { radius_x, .. },
                } => Some(radius_x.value * 2.0),
                _ => None,
            },
            "ellipse_sh" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Ellipse { radius_y, .. },
                } => Some(radius_y.value * 2.0),
                _ => None,
            },
            "shape_dash" => match &layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Rectangle { dash, .. }
                        | ShapeType::Ellipse { dash, .. }
                        | ShapeType::Path { dash, .. },
                } => Some(dash.value),
                _ => None,
            },
            "shape_dash_gap" => match &layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Rectangle { dash_gap, .. }
                        | ShapeType::Ellipse { dash_gap, .. }
                        | ShapeType::Path { dash_gap, .. },
                } => Some(dash_gap.value),
                _ => None,
            },
            "shape_dash_offset" => match &layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Rectangle { dash_offset, .. }
                        | ShapeType::Ellipse { dash_offset, .. }
                        | ShapeType::Path { dash_offset, .. },
                } => Some(dash_offset.value),
                _ => None,
            },
            "shape_stroke_width" => match &layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Rectangle { stroke_width, .. }
                        | ShapeType::Ellipse { stroke_width, .. }
                        | ShapeType::Path { stroke_width, .. },
                } => Some(stroke_width.value),
                _ => None,
            },
            _ => {
                // Shader Lab scalar (sl:) and component (slc:) keys.
                let (rest, is_component) = match (key.strip_prefix("slc:"), key.strip_prefix("sl:"))
                {
                    (Some(r), _) => (r, true),
                    (_, Some(r)) => (r, false),
                    _ => {
                        let rest = key.strip_prefix("fx:")?;
                        let parts: Vec<&str> = rest.split(':').collect();
                        if parts.len() < 2 {
                            return None;
                        }
                        let prop = layer.get_effect(parts[0])?.get_param_property(parts[1])?;
                        return Some(if prop.is_animated() {
                            prop.evaluate_at(&current_tc)
                        } else {
                            prop.value
                        });
                    }
                };
                let parts: Vec<&str> = rest.split(':').collect();
                if parts.len() < 2 {
                    return None;
                }
                let effect = layer.get_effect(parts[0])?;
                let resolved = effect.resolved_shader_values();
                let value = resolved.iter().find(|(n, _)| n == parts[1])?.1.clone();
                let idx = if is_component {
                    parts.get(2)?.parse::<usize>().ok()?
                } else {
                    0
                };
                Some(match value {
                    project::ShaderParamValue::Float(v) => v,
                    project::ShaderParamValue::Int(v) => v as f32,
                    project::ShaderParamValue::Bool(v) => {
                        if v {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    project::ShaderParamValue::Vec2(a) => a.get(idx).copied().unwrap_or(0.0),
                    project::ShaderParamValue::Vec3(a) => a.get(idx).copied().unwrap_or(0.0),
                    project::ShaderParamValue::Vec4(a) => a.get(idx).copied().unwrap_or(0.0),
                    project::ShaderParamValue::Color(c) => {
                        [c.r, c.g, c.b, c.a].get(idx).copied().unwrap_or(0.0)
                    }
                })
            }
        }
    }

    /// Set a scrubbed property to an absolute value (keyboard entry).
    /// Returns false for unknown keys. Mirrors the drag/wheel key universe
    /// (`anchor_x`, `pos_*`, `scale_*`, `rotation`, `opacity`, `solid_*`,
    /// `font_size`, `rect_*`, `ellipse_*`, `fx:<effect>:<param>`).
    pub fn set_scrub_value(&mut self, key: &str, v: f32) -> bool {
        if !v.is_finite() {
            return false;
        }
        let current_tc = self.clock.timecode();
        match key {
            "pos_x" | "pos_y" | "anchor_x" | "anchor_y" => {
                let (cx0, cy0) = {
                    let comp = match self.active_composition() {
                        Some(c) => c,
                        None => return false,
                    };
                    let layer =
                        match comp.get_layer(self.selected_layer_id.as_deref().unwrap_or("")) {
                            Some(l) => l,
                            None => return false,
                        };
                    let p = if key.starts_with("pos_") {
                        if layer.transform.position.is_animated() {
                            layer.transform.position.evaluate_at(&current_tc)
                        } else {
                            layer.transform.position.value
                        }
                    } else if layer.transform.anchor_point.is_animated() {
                        layer.transform.anchor_point.evaluate_at(&current_tc)
                    } else {
                        layer.transform.anchor_point.value
                    };
                    (p.x, p.y)
                };
                match key {
                    "pos_x" => self.nudge_position(v - cx0, 0.0),
                    "pos_y" => self.nudge_position(0.0, v - cy0),
                    "anchor_x" => self.nudge_anchor(v - cx0, 0.0),
                    _ => self.nudge_anchor(0.0, v - cy0),
                }
                true
            }
            "scale_x" | "scale_y" | "scale_u" => {
                let (linked, cx0, cy0) = {
                    let comp = match self.active_composition() {
                        Some(c) => c,
                        None => return false,
                    };
                    let layer =
                        match comp.get_layer(self.selected_layer_id.as_deref().unwrap_or("")) {
                            Some(l) => l,
                            None => return false,
                        };
                    let s = if layer.transform.scale.is_animated() {
                        layer.transform.scale.evaluate_at(&current_tc)
                    } else {
                        layer.transform.scale.value
                    };
                    (layer.transform.scale_uniform, s.x, s.y)
                };
                if linked || key == "scale_u" {
                    // Uniform: a single value drives both axes.
                    self.nudge_scale(v - cx0, 0.0);
                } else if key == "scale_x" {
                    self.nudge_scale(v - cx0, 0.0);
                } else {
                    self.nudge_scale(0.0, v - cy0);
                }
                true
            }
            "rotation" => {
                let cur = {
                    let comp = match self.active_composition() {
                        Some(c) => c,
                        None => return false,
                    };
                    let layer =
                        match comp.get_layer(self.selected_layer_id.as_deref().unwrap_or("")) {
                            Some(l) => l,
                            None => return false,
                        };
                    if layer.transform.rotation.is_animated() {
                        layer.transform.rotation.evaluate_at(&current_tc)
                    } else {
                        layer.transform.rotation.value
                    }
                };
                self.nudge_rotation(v - cur);
                true
            }
            "pos_z" | "anchor_z" | "rot_x" | "rot_y" => {
                let Some(cur) = self.scrub_current_value(key) else {
                    return false;
                };
                let delta = v - cur;
                match key {
                    "pos_z" => self.nudge_position_z(delta),
                    "anchor_z" => self.nudge_anchor_z(delta),
                    "rot_x" => self.nudge_rotation_x(delta),
                    _ => self.nudge_rotation_y(delta),
                }
                true
            }
            "opacity" => {
                let cur = {
                    let comp = match self.active_composition() {
                        Some(c) => c,
                        None => return false,
                    };
                    let layer =
                        match comp.get_layer(self.selected_layer_id.as_deref().unwrap_or("")) {
                            Some(l) => l,
                            None => return false,
                        };
                    if layer.opacity.is_animated() {
                        layer.opacity.evaluate_at(&current_tc)
                    } else {
                        layer.opacity.value
                    }
                };
                self.nudge_opacity(v - cur);
                true
            }
            "font_size" => {
                if let Some(id) = self.selected_layer_id.clone() {
                    self.set_layer_font_size(&id, v).is_ok()
                } else {
                    false
                }
            }
            "solid_w" | "solid_h" => {
                let (id, w, h) = {
                    let comp = match self.active_composition() {
                        Some(c) => c,
                        None => return false,
                    };
                    let lid = match self.selected_layer_id.clone() {
                        Some(l) => l,
                        None => return false,
                    };
                    let layer = match comp.get_layer(&lid) {
                        Some(l) => l,
                        None => return false,
                    };
                    match &layer.source {
                        LayerSource::Solid { width, height, .. } => (lid, *width, *height),
                        _ => return false,
                    }
                };
                let (nw, nh) = if key == "solid_w" {
                    (v.max(1.0) as u32, h)
                } else {
                    (w, v.max(1.0) as u32)
                };
                self.set_layer_solid_dimensions(&id, nw, nh).is_ok()
            }
            "rect_w" | "rect_h" | "rect_cr" => {
                if let Some(id) = self.selected_layer_id.clone() {
                    let (w, h, cr, linked) = {
                        let comp = match self.active_composition() {
                            Some(c) => c,
                            None => return false,
                        };
                        let layer = match comp.get_layer(&id) {
                            Some(l) => l,
                            None => return false,
                        };
                        match &layer.source {
                            LayerSource::Shape {
                                shape_type:
                                    ShapeType::Rectangle {
                                        width,
                                        height,
                                        corner_radius,
                                        size_linked,
                                        ..
                                    },
                            } => (width.value, height.value, corner_radius.value, *size_linked),
                            _ => return false,
                        }
                    };
                    // Linked Size scales proportionally (AE-style).
                    match key {
                        "rect_w" => {
                            let nw = v.max(1.0);
                            let nh = if linked && w > 0.0 { h * nw / w } else { h };
                            self.set_layer_rect_dimensions(&id, nw, nh, cr).is_ok()
                        }
                        "rect_h" => {
                            let nh = v.max(1.0);
                            let nw = if linked && h > 0.0 { w * nh / h } else { w };
                            self.set_layer_rect_dimensions(&id, nw, nh, cr).is_ok()
                        }
                        _ => self
                            .set_layer_rect_dimensions(&id, w, h, v.max(0.0))
                            .is_ok(),
                    }
                } else {
                    false
                }
            }
            "ellipse_rx" | "ellipse_ry" => {
                if let Some(id) = self.selected_layer_id.clone() {
                    let (rx, ry, linked) = {
                        let comp = match self.active_composition() {
                            Some(c) => c,
                            None => return false,
                        };
                        let layer = match comp.get_layer(&id) {
                            Some(l) => l,
                            None => return false,
                        };
                        match &layer.source {
                            LayerSource::Shape {
                                shape_type:
                                    ShapeType::Ellipse {
                                        radius_x,
                                        radius_y,
                                        size_linked,
                                        ..
                                    },
                            } => (radius_x.value, radius_y.value, *size_linked),
                            _ => return false,
                        }
                    };
                    // Linked Size scales proportionally (diameters stay in ratio).
                    let (nrx, nry) = if key == "ellipse_rx" {
                        let nrx = v.max(1.0);
                        (
                            nrx,
                            if linked && rx > 0.0 {
                                ry * nrx / rx
                            } else {
                                ry
                            },
                        )
                    } else {
                        let nry = v.max(1.0);
                        (
                            if linked && ry > 0.0 {
                                rx * nry / ry
                            } else {
                                rx
                            },
                            nry,
                        )
                    };
                    self.set_layer_ellipse_radii(&id, nrx, nry).is_ok()
                } else {
                    false
                }
            }
            // Ellipse Size row commits diameters (halved into radii),
            // linked proportionally like rectangles.
            "ellipse_sw" | "ellipse_sh" => {
                if let Some(id) = self.selected_layer_id.clone() {
                    let (rx, ry, linked) = {
                        let comp = match self.active_composition() {
                            Some(c) => c,
                            None => return false,
                        };
                        let layer = match comp.get_layer(&id) {
                            Some(l) => l,
                            None => return false,
                        };
                        match &layer.source {
                            LayerSource::Shape {
                                shape_type:
                                    ShapeType::Ellipse {
                                        radius_x,
                                        radius_y,
                                        size_linked,
                                        ..
                                    },
                            } => (radius_x.value, radius_y.value, *size_linked),
                            _ => return false,
                        }
                    };
                    let (nrx, nry) = if key == "ellipse_sw" {
                        let nrx = (v.max(2.0)) / 2.0;
                        (
                            nrx,
                            if linked && rx > 0.0 {
                                ry * nrx / rx
                            } else {
                                ry
                            },
                        )
                    } else {
                        let nry = (v.max(2.0)) / 2.0;
                        (
                            if linked && ry > 0.0 {
                                rx * nry / ry
                            } else {
                                rx
                            },
                            nry,
                        )
                    };
                    self.set_layer_ellipse_radii(&id, nrx, nry).is_ok()
                } else {
                    false
                }
            }
            "shape_dash" | "shape_dash_gap" | "shape_dash_offset" => {
                if let Some(id) = self.selected_layer_id.clone() {
                    let field = match key {
                        "shape_dash" => "dash",
                        "shape_dash_gap" => "dash_gap",
                        _ => "dash_offset",
                    };
                    self.set_layer_shape_dash(&id, field, v.max(0.0)).is_ok()
                } else {
                    false
                }
            }
            "shape_stroke_width" => {
                if let Some(id) = self.selected_layer_id.clone() {
                    self.set_layer_shape_stroke_width(&id, v.max(0.0)).is_ok()
                } else {
                    false
                }
            }
            _ => {
                if let Some(rest) = key.strip_prefix("slcl:") {
                    // slcl:<effect>:<param> (linked typed entry: one value
                    // for every component).
                    let parts: Vec<&str> = rest.split(':').collect();
                    if parts.len() >= 2 {
                        return self
                            .set_shaderlab_all_components(parts[0], parts[1], v)
                            .is_ok();
                    }
                    return false;
                }
                if let Some(rest) = key.strip_prefix("slc:") {
                    // slc:<effect>:<param>:<index>
                    let parts: Vec<&str> = rest.split(':').collect();
                    if parts.len() >= 3 {
                        if let Ok(idx) = parts[2].parse::<usize>() {
                            return self
                                .set_shaderlab_component(parts[0], parts[1], idx, v)
                                .is_ok();
                        }
                    }
                    return false;
                }
                if let Some(rest) = key.strip_prefix("sl:") {
                    // sl:<effect>:<param>
                    let parts: Vec<&str> = rest.split(':').collect();
                    if parts.len() >= 2 {
                        return self.set_shaderlab_param(parts[0], parts[1], v).is_ok();
                    }
                    return false;
                }
                if let Some(rest) = key.strip_prefix("fx:") {
                    let parts: Vec<&str> = rest.split(':').collect();
                    if parts.len() >= 2 {
                        let (lid, cur) = {
                            let comp = match self.active_composition() {
                                Some(c) => c,
                                None => return false,
                            };
                            let lid = match self.selected_layer_id.clone() {
                                Some(l) => l,
                                None => return false,
                            };
                            let layer = match comp.get_layer(&lid) {
                                Some(l) => l,
                                None => return false,
                            };
                            let fx = match layer.get_effect(parts[0]) {
                                Some(f) => f,
                                None => return false,
                            };
                            let prop = match fx.get_param_property(parts[1]) {
                                Some(p) => p,
                                None => return false,
                            };
                            let cur = if prop.is_animated() {
                                prop.evaluate_at(&current_tc)
                            } else {
                                prop.value
                            };
                            (lid, cur)
                        };
                        return self
                            .nudge_layer_effect_param(&lid, parts[0], parts[1], v - cur)
                            .is_ok();
                    }
                }
                if let Some(rest) = key.strip_prefix("mask:") {
                    // mask:<layer>:<mask>:<param> (absolute set via delta).
                    let parts: Vec<&str> = rest.split(':').collect();
                    if parts.len() >= 3 {
                        let (lid, mid, param) = (parts[0], parts[1], parts[2]);
                        let cur = {
                            let comp = match self.active_composition() {
                                Some(c) => c,
                                None => return false,
                            };
                            let layer = match comp.get_layer(lid) {
                                Some(l) => l,
                                None => return false,
                            };
                            let mask = match layer.get_mask(mid) {
                                Some(m) => m,
                                None => return false,
                            };
                            if let Some(v) = mask.transform_value(param, &current_tc) {
                                v
                            } else {
                                let prop = match mask.get_param_property(param) {
                                    Some(p) => p,
                                    None => return false,
                                };
                                if prop.is_animated() {
                                    prop.evaluate_at(&current_tc)
                                } else {
                                    prop.value
                                }
                            }
                        };
                        return self.nudge_mask_param(lid, mid, param, v - cur).is_ok();
                    }
                }
                // Text scalar scrub keys (`text_tracking`, `text_leading`,
                // `text_stroke_w`, `text_baseline`, `text_box_w`); the key
                // carries an optional `:<mult100>` suffix.
                let text_field = match key.split(':').next().unwrap_or(key) {
                    "text_tracking" => Some("tracking"),
                    "text_leading" => Some("leading"),
                    "text_stroke_w" => Some("stroke_width"),
                    "text_baseline" => Some("baseline_shift"),
                    "text_box_w" => Some("box_width"),
                    "text_box_h" => Some("box_height"),
                    _ => None,
                };
                if let Some(field) = text_field {
                    let lid = match self.selected_layer_id.clone() {
                        Some(l) => l,
                        None => return false,
                    };
                    return self.set_layer_text_scalar(&lid, field, v).is_ok();
                }
                if key == "font_weight" || key == "text_weight" {
                    let lid = match self.selected_layer_id.clone() {
                        Some(l) => l,
                        None => return false,
                    };
                    return self
                        .set_layer_font_weight(&lid, v.clamp(100.0, 900.0).round() as u16)
                        .is_ok();
                }
                false
            }
        }
    }

    /// Nudge scale of the selected layer by `(dx, dy)` percent.
    pub fn nudge_scale(&mut self, dx: f32, dy: f32) {
        if let Some(id) = self.selected_layer_id.clone() {
            self.nudge_layer_scale(&id, dx, dy);
        }
    }

    /// Set absolute rotation on a layer (viewport gizmo). Keyframe-aware.
    pub fn set_layer_rotation(&mut self, layer_id: &str, deg: f32) {
        if !deg.is_finite() {
            return;
        }
        let current_tc = self.clock.timecode();
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                layer.transform.rotation.set_value(deg);
                if layer.transform.rotation.is_animated() {
                    layer
                        .transform
                        .rotation
                        .add_keyframe(Keyframe::new(current_tc, deg));
                }
            }
        }
    }

    /// Set absolute scale on a layer in percent (viewport gizmo).
    /// Keyframe-aware; bypasses the uniform link (the gizmo drives axes).
    pub fn set_layer_scale(&mut self, layer_id: &str, x: f32, y: f32) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        let current_tc = self.clock.timecode();
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                let v = Vec2::new(x.max(1.0), y.max(1.0));
                layer.transform.scale.set_value(v);
                if layer.transform.scale.is_animated() {
                    layer
                        .transform
                        .scale
                        .add_keyframe(Keyframe::new(current_tc, v));
                }
            }
        }
    }

    /// Set absolute position on a layer in composition px (viewport gizmo).
    pub fn set_layer_position(&mut self, layer_id: &str, pos: Vec2) {
        if !pos.x.is_finite() || !pos.y.is_finite() {
            return;
        }
        let current_tc = self.clock.timecode();
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                layer.transform.position.set_value(pos);
                if layer.transform.position.is_animated() {
                    layer
                        .transform
                        .position
                        .add_keyframe(Keyframe::new(current_tc, pos));
                }
            }
        }
    }

    /// Set absolute anchor on a layer in layer-local px (viewport gizmo).
    pub fn set_layer_anchor(&mut self, layer_id: &str, anchor: Vec2) {
        if !anchor.x.is_finite() || !anchor.y.is_finite() {
            return;
        }
        let current_tc = self.clock.timecode();
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                layer.transform.anchor_point.set_value(anchor);
                if layer.transform.anchor_point.is_animated() {
                    layer
                        .transform
                        .anchor_point
                        .add_keyframe(Keyframe::new(current_tc, anchor));
                }
            }
        }
    }

    /// Pan-Behind-style anchor move: shifts the pivot by a layer-local delta
    /// while counter-moving position so rendered pixels stay put.
    pub fn move_layer_anchor(&mut self, layer_id: &str, d_local: Vec2) {
        if !d_local.x.is_finite() || !d_local.y.is_finite() {
            return;
        }
        // World-space shift of the pivot under the current rotation/scale.
        let (anchor, world_shift) = {
            let comp = match self.active_composition() {
                Some(c) => c,
                None => return,
            };
            let layer = match comp.get_layer(layer_id) {
                Some(l) => l,
                None => return,
            };
            let current_tc = self.clock.timecode();
            let rot = layer
                .transform
                .rotation
                .evaluate_at(&current_tc)
                .to_radians();
            let sc = layer.transform.scale.evaluate_at(&current_tc);
            let (sx, sy) = (sc.x / 100.0, sc.y / 100.0);
            let (cos, sin) = (rot.cos(), rot.sin());
            // R * S * d (layer-local delta into world px).
            let wx = (d_local.x * sx) * cos - (d_local.y * sy) * sin;
            let wy = (d_local.x * sx) * sin + (d_local.y * sy) * cos;
            let anchor = if layer.transform.anchor_point.is_animated() {
                layer.transform.anchor_point.evaluate_at(&current_tc)
            } else {
                layer.transform.anchor_point.value
            };
            let pos = if layer.transform.position.is_animated() {
                layer.transform.position.evaluate_at(&current_tc)
            } else {
                layer.transform.position.value
            };
            (anchor, (pos, Vec2::new(wx, wy)))
        };
        let (pos, shift) = world_shift;
        self.set_layer_anchor(layer_id, anchor + d_local);
        self.set_layer_position(layer_id, pos + shift);
    }
}
