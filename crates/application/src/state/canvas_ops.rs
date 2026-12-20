// Split from state.rs (Phase 3): EditorState impl part.
use super::*;

impl EditorState {
    /// layer (if any). Deterministic routing that does not depend on prior
    /// selection or sibling hit-test order:
    /// 1. active mask edit target → append (layer-local),
    /// 2. picked Path shape → select + append (layer-local),
    /// 3. picked Text layer → select + baseline point (layer-local),
    /// 4. otherwise → new Path layer.
    ///
    /// Returns the affected layer id.
    pub fn pen_press_at(&mut self, point: Vec2, picked: Option<String>) -> Result<String, String> {
        self.checkpoint();

        // 1. Mask editing wins while armed and valid.
        if let Some((lid, mid)) = self.active_mask_edit.clone() {
            let mask_opt = self
                .active_composition()
                .and_then(|c| c.get_layer(&lid))
                .and_then(|l| l.get_mask(&mid))
                .cloned();
            if let Some(mask) = mask_opt {
                let local = self.comp_to_layer_local(&lid, point).unwrap_or(point);
                // Close the mask when clicking near the first point (if it has >= 3 points)
                if mask.path.value.points.len() >= 3 {
                    let first_p = mask.path.value.points[0].pos;
                    if (local - first_p).length() <= 24.0 {
                        if let Some(comp) = self.active_composition_mut() {
                            if let Some(layer) = comp.get_layer_mut(&lid) {
                                if let Some(m) = layer.get_mask_mut(&mid) {
                                    m.path.value.close();
                                }
                            }
                        }
                        self.active_mask_edit = None;
                        return Ok(lid);
                    }
                }
                self.append_mask_point(&lid, &mid, local)?;
                return Ok(lid);
            } else {
                self.active_mask_edit = None;
            }
        }

        // 2. If the currently selected layer is an unclosed Path shape or Text layer, continue drawing on it!
        if let Some(sel_id) = self.selected_layer_id.clone() {
            let (is_unclosed_path, is_text) = self
                .active_composition()
                .and_then(|c| c.get_layer(&sel_id))
                .map(|l| {
                    let is_unclosed_path = match &l.source {
                        LayerSource::Shape {
                            shape_type: ShapeType::Path { path_data, .. },
                        } => !Path::from_svg(path_data).closed,
                        _ => false,
                    };
                    let is_text = matches!(&l.source, LayerSource::Text { .. });
                    (is_unclosed_path, is_text)
                })
                .unwrap_or((false, false));

            if is_unclosed_path {
                let local = self.comp_to_layer_local(&sel_id, point);
                let p = local.unwrap_or(point);
                let comp = self
                    .active_composition_mut()
                    .ok_or_else(|| "No active composition".to_string())?;
                let layer = comp
                    .get_layer_mut(&sel_id)
                    .ok_or_else(|| format!("Layer {sel_id} not found"))?;
                if let LayerSource::Shape {
                    shape_type: ShapeType::Path { path_data, .. },
                } = &mut layer.source
                {
                    let path = Path::from_svg(path_data);
                    if path.points.len() >= 3 {
                        let first_p = path.points[0].pos;
                        if (p - first_p).length() <= 24.0 {
                            let mut p_closed = path;
                            p_closed.close();
                            *path_data = p_closed.to_svg();
                            return Ok(sel_id);
                        }
                    }
                    path_data.push_str(&format!(" L {:.1} {:.1}", p.x, p.y));
                }
                // Pivot tracks the path bounding-box center as it grows.
                self.snap_pivot_to_content_center(&sel_id);
                return Ok(sel_id);
            } else if is_text {
                let local = self.comp_to_layer_local(&sel_id, point).unwrap_or(point);
                self.append_text_path_point(&sel_id, local)?;
                return Ok(sel_id);
            }
        }

        // 3. Ignore background solid as a hit-test target for mask creation
        let is_bg = picked
            .as_deref()
            .map(|id| {
                id == "layer_bg"
                    || self
                        .active_composition()
                        .and_then(|c| c.get_layer(id))
                        .map(|l| l.name.to_lowercase().contains("background"))
                        .unwrap_or(false)
            })
            .unwrap_or(false);
        let picked = if is_bg { None } else { picked };

        // 4. Route by picked layer under the cursor
        if let Some(pid) = picked {
            let (is_path_shape, is_text) = self
                .active_composition()
                .and_then(|c| c.get_layer(&pid))
                .map(|l| {
                    (
                        matches!(
                            &l.source,
                            LayerSource::Shape {
                                shape_type: ShapeType::Path { .. }
                            }
                        ),
                        matches!(&l.source, LayerSource::Text { .. }),
                    )
                })
                .unwrap_or((false, false));

            let local = self.comp_to_layer_local(&pid, point).unwrap_or(point);
            self.select_layer(Some(pid.clone()));

            if is_path_shape {
                let comp = self
                    .active_composition_mut()
                    .ok_or_else(|| "No active composition".to_string())?;
                let layer = comp
                    .get_layer_mut(&pid)
                    .ok_or_else(|| format!("Layer {pid} not found"))?;
                if let LayerSource::Shape {
                    shape_type: ShapeType::Path { path_data, .. },
                } = &mut layer.source
                {
                    let mut path = Path::from_svg(path_data);
                    if path.points.len() >= 3 {
                        let first_p = path.points[0].pos;
                        if (local - first_p).length() <= 24.0 {
                            path.close();
                            *path_data = path.to_svg();
                            return Ok(pid);
                        }
                    }
                    path.line_to(local);
                    *path_data = path.to_svg();
                }
                // Pivot tracks the path bounding-box center as it grows.
                self.snap_pivot_to_content_center(&pid);
                return Ok(pid);
            } else if is_text {
                self.append_text_path_point(&pid, local)?;
                return Ok(pid);
            } else {
                // For any other layer (Solid, Image, Video, Shape Rect/Ellipse):
                // PEN TOOL CREATES & EDITS A MASK BY DEFAULT!
                let comp = self
                    .active_composition_mut()
                    .ok_or_else(|| "No active composition".to_string())?;
                let layer = comp
                    .get_layer_mut(&pid)
                    .ok_or_else(|| format!("Layer {pid} not found"))?;

                // If layer already has an unclosed mask, continue drawing on it:
                if let Some(unclosed_m) =
                    layer.masks.iter_mut().rev().find(|m| !m.path.value.closed)
                {
                    let mid = unclosed_m.id.clone();
                    if unclosed_m.path.value.points.len() >= 3 {
                        let first_p = unclosed_m.path.value.points[0].pos;
                        if (local - first_p).length() <= 24.0 {
                            unclosed_m.path.value.close();
                            self.active_mask_edit = None;
                            return Ok(pid);
                        }
                    }
                    unclosed_m.path.value.line_to(local);
                    self.active_mask_edit = Some((pid.clone(), mid));
                    return Ok(pid);
                }

                // Otherwise create a new mask starting with this point:
                let mid = next_mask_id(layer);
                let name = format!("Mask {}", layer.masks.len() + 1);
                let mut initial_path = Path::new();
                initial_path.line_to(local);
                layer.masks.push(Mask::with_path(&mid, name, initial_path));
                self.active_mask_edit = Some((pid.clone(), mid));
                return Ok(pid);
            }
        }

        // 5. No layer picked under cursor (empty space or background): fresh path layer
        let (frame_rate, duration) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            (comp.frame_rate, comp.duration)
        };

        let layer_id = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let mut counter = comp.layers.len() + 1;
            let mut id = format!("layer_path_{counter}");
            while comp.get_layer(&id).is_some() {
                counter += 1;
                id = format!("layer_path_{counter}");
            }
            id
        };

        let in_pt = TimeCode::zero(frame_rate);
        let out_pt = duration;
        let fill = self.tool_shape_fill;
        let (fill, stroke_width) = match self.tool_path_mode {
            PathDrawMode::Fill => (fill, 0.0),
            PathDrawMode::Stroke => (Color::TRANSPARENT, self.tool_path_width),
            PathDrawMode::Both => (fill, self.tool_path_width),
        };
        let mut layer = Layer::shape(
            &layer_id,
            "Path",
            ShapeType::Path {
                path_data: format!("M {:.1} {:.1}", point.x, point.y),
                fill: Property::new("Fill", fill),
                fill_gradient: None,
                stroke: Property::new("Stroke", self.tool_shape_fill),
                stroke_width: Property::new("Stroke Width", stroke_width),
                line_cap: "round".to_string(),
                line_join: "round".to_string(),
                stroke_position: "center".to_string(),
                dash: Property::new("Dash", 0.0),
                dash_gap: Property::new("Dash Gap", 0.0),
                dash_offset: Property::new("Dash Offset", 0.0),
                width_profile: Vec::new(),
            },
            in_pt,
            out_pt,
        );
        // Pivot at the first drawn point (position counter-moves, so the
        // point still renders exactly where clicked); scaling/rotating
        // then pivots on the drawn path instead of the comp origin.
        layer.transform.anchor_point.set_value(point);
        layer.transform.position.set_value(point);

        let comp_mut = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        comp_mut
            .insert_layer(0, layer)
            .map_err(|e| format!("Failed to add path layer: {e:?}"))?;

        self.selected_layer_id = Some(layer_id.clone());
        Ok(layer_id)
    }

    /// Text-tool press: select the topmost text layer under the cursor for
    /// in-Properties editing, else create a new text layer at the point.
    pub fn text_press_at(&mut self, point: Vec2, picked: Option<String>) -> Result<String, String> {
        if let Some(pid) = picked {
            let is_text = self
                .active_composition()
                .and_then(|c| c.get_layer(&pid))
                .map(|l| matches!(l.source, LayerSource::Text { .. }))
                .unwrap_or(false);
            if is_text {
                self.checkpoint();
                self.select_layer(Some(pid.clone()));
                return Ok(pid);
            }
        }
        self.add_text_layer("New Text Layer", Some(point))
    }

    /// Add a vector path point using the Pen tool. Delegates to `pen_press_at`
    /// to preserve mask-by-default behavior and point-by-point drawing.
    pub fn add_pen_point(&mut self, point: Vec2) -> Result<String, String> {
        self.pen_press_at(point, None)
    }

    /// Duplicate the specified layer in the active composition.
    pub fn duplicate_layer(&mut self, layer_id: &str) -> Result<String, String> {
        self.checkpoint();
        let layer = self
            .active_composition()
            .ok_or_else(|| "No active composition".to_string())?
            .get_layer(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?
            .clone();
        self.insert_layer_copy(layer, layer_id)
    }

    /// Copy a layer snapshot to the layer clipboard (no mutation).
    pub fn copy_layer(&mut self, layer_id: &str) -> Result<(), String> {
        let layer = self
            .active_composition()
            .ok_or_else(|| "No active composition".to_string())?
            .get_layer(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?
            .clone();
        self.layer_clipboard = Some(layer);
        Ok(())
    }

    /// Paste the copied layer into the active composition (fresh id, top).
    pub fn paste_copied_layer(&mut self) -> Result<String, String> {
        self.checkpoint();
        let layer = self
            .layer_clipboard
            .clone()
            .ok_or_else(|| "Layer clipboard is empty".to_string())?;
        let base_id = layer.id.clone();
        self.insert_layer_copy(layer, &base_id)
    }

    /// Copy an asset id to the asset clipboard (no mutation).
    pub fn copy_asset(&mut self, asset_id: &str) -> Result<(), String> {
        if self.project.get_asset(asset_id).is_none() {
            return Err(format!("Asset {asset_id} not found"));
        }
        self.asset_clipboard = Some(asset_id.to_string());
        Ok(())
    }

    /// Paste the copied asset as a new layer in the active composition.
    pub fn paste_copied_asset(&mut self) -> Result<String, String> {
        let aid = self
            .asset_clipboard
            .clone()
            .ok_or_else(|| "Asset clipboard is empty".to_string())?;
        self.add_asset_layer(&aid)
    }

    /// Insert a layer snapshot with a fresh id + "Copy" name at the top of
    /// the active composition. Shared by duplicate and clipboard paste so
    /// both stay consistent (callers checkpoint first).
    pub(super) fn insert_layer_copy(
        &mut self,
        mut layer: Layer,
        base_id: &str,
    ) -> Result<String, String> {
        let comp = self
            .active_composition()
            .ok_or_else(|| "No active composition".to_string())?;

        let new_id = {
            let mut counter = comp.layers.len() + 1;
            let mut id = format!("{base_id}_copy_{counter}");
            while comp.get_layer(&id).is_some() {
                counter += 1;
                id = format!("{base_id}_copy_{counter}");
            }
            id
        };

        layer.id = new_id.clone();
        layer.name = format!("{} Copy", layer.name);

        let comp_mut = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        comp_mut
            .insert_layer(0, layer)
            .map_err(|e| format!("Failed to add duplicated layer: {e:?}"))?;

        self.selected_layer_id = Some(new_id.clone());
        Ok(new_id)
    }

    /// Duplicate the currently selected layer.
    pub fn duplicate_selected_layer(&mut self) -> Result<String, String> {
        self.checkpoint();
        let sel_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;
        self.duplicate_layer(&sel_id)
    }

    /// Calculate the center point of a layer's content in local coordinates.
    pub fn layer_content_center(&self, layer: &Layer) -> Vec2 {
        let (w, h) = match &layer.source {
            LayerSource::Solid { width, height, .. } => (*width as f32, *height as f32),
            LayerSource::Image { asset_id } => {
                if let Some(asset) = self.project.get_asset(asset_id) {
                    let (dw, dh) = image::image_dimensions(&asset.path).unwrap_or((1920, 1080));
                    (dw as f32, dh as f32)
                } else {
                    (1920.0, 1080.0)
                }
            }
            LayerSource::Video { asset_id, .. } => self
                .project
                .get_asset(asset_id)
                .and_then(|a| crate::video::probe_video(std::path::Path::new(&a.path)))
                .map(|v| {
                    let (w, h) = crate::video::scaled_video_dims(&v);
                    (w as f32, h as f32)
                })
                .unwrap_or((1920.0, 1080.0)),
            LayerSource::Text {
                font_size,
                text,
                box_width,
                box_height,
                stroke_width,
                ..
            } => {
                let bw = box_width.value;
                let bh = box_height.value;
                if bw > 0.0 && bh > 0.0 {
                    (bw, bh)
                } else {
                    // Raster box grows by the stroke on every side
                    // (layer_base_dims), so the drawn center includes it.
                    let sw = stroke_width.value.max(0.0);
                    let len = text.value.chars().count().max(1) as f32;
                    let fs = font_size.value;
                    let est_w = if bw > 0.0 {
                        bw
                    } else {
                        (len * fs * 0.6 + 40.0 + sw * 2.0).max(100.0)
                    };
                    let est_h = if bh > 0.0 {
                        bh
                    } else {
                        (fs * 1.4 + 20.0 + sw * 2.0).max(40.0)
                    };
                    (est_w, est_h)
                }
            }
            LayerSource::Shape { shape_type } => match shape_type {
                ShapeType::Rectangle { width, height, .. } => {
                    let pad = Self::outer_pad_of(&layer.source);
                    (width.value + 2.0 * pad, height.value + 2.0 * pad)
                }
                ShapeType::Ellipse {
                    radius_x, radius_y, ..
                } => {
                    let pad = Self::outer_pad_of(&layer.source);
                    (
                        radius_x.value * 2.0 + 2.0 * pad,
                        radius_y.value * 2.0 + 2.0 * pad,
                    )
                }
                ShapeType::Path { path_data, .. } => {
                    match project::Path::from_svg(path_data).frame(8.0) {
                        Some((origin, size)) => return origin + size * 0.5,
                        None => (400.0, 300.0),
                    }
                }
            },
            LayerSource::Adjustment => {
                if let Some(comp) = self.active_composition() {
                    (comp.width as f32, comp.height as f32)
                } else {
                    (1920.0, 1080.0)
                }
            }
            _ => (400.0, 300.0),
        };
        Vec2::new(w * 0.5, h * 0.5)
    }

    /// Reset transform properties of the specified layer to defaults:
    /// Position is reset to (0, 0), and Anchor Point is reset to the center of the content.
    pub fn reset_layer_transform(&mut self, layer_id: &str) {
        self.checkpoint();
        let center = if let Some(comp) = self.active_composition() {
            if let Some(layer) = comp.get_layer(layer_id) {
                self.layer_content_center(layer)
            } else {
                Vec2::ZERO
            }
        } else {
            Vec2::ZERO
        };
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                layer.transform = project::Transform::default();
                layer.transform.position.set_value(Vec2::ZERO);
                layer.transform.anchor_point.set_value(center);
                layer.transform.scale.set_value(Vec2::SCALE_100);
                layer.transform.rotation.set_value(0.0);
                layer.opacity.set_value(100.0);
                // Also clear keyframes so the reset takes full effect:
                layer.transform.position.keyframes_mut().clear();
                layer.transform.anchor_point.keyframes_mut().clear();
                layer.transform.scale.keyframes_mut().clear();
                layer.transform.rotation.keyframes_mut().clear();
                layer.transform.position_z.keyframes_mut().clear();
                layer.transform.anchor_z.keyframes_mut().clear();
                layer.transform.rotation_x.keyframes_mut().clear();
                layer.transform.rotation_y.keyframes_mut().clear();
                layer.opacity.keyframes_mut().clear();
            }
        }
    }

    /// Move an existing keyframe on the given property path to a new timecode (in seconds).
    /// Returns true if a keyframe was found and moved.
    pub fn move_layer_keyframe_time(
        &mut self,
        layer_id: &str,
        prop_path: &str,
        from_time_s: f64,
        to_time_s: f64,
    ) -> bool {
        let fps = match self.active_composition() {
            Some(c) => c.frame_rate,
            None => return false,
        };
        let comp = match self.active_composition_mut() {
            Some(c) => c,
            None => return false,
        };
        let layer = match comp.get_layer_mut(layer_id) {
            Some(l) => l,
            None => return false,
        };
        let tol = 0.5 / fps.max(1.0);
        let new_tc = TimeCode::from_seconds(to_time_s.max(0.0), fps);

        match prop_path {
            "transform.anchor_point" => {
                let prop = &mut layer.transform.anchor_point;
                if let Some(idx) = prop
                    .keyframes()
                    .iter()
                    .position(|k| (k.time_seconds() - from_time_s).abs() <= tol)
                {
                    let mut kf = prop.keyframes()[idx].clone();
                    kf.time = new_tc;
                    prop.keyframes_mut().remove(idx);
                    prop.add_keyframe(kf);
                    return true;
                }
            }
            "transform.position" => {
                let prop = &mut layer.transform.position;
                if let Some(idx) = prop
                    .keyframes()
                    .iter()
                    .position(|k| (k.time_seconds() - from_time_s).abs() <= tol)
                {
                    let mut kf = prop.keyframes()[idx].clone();
                    kf.time = new_tc;
                    prop.keyframes_mut().remove(idx);
                    prop.add_keyframe(kf);
                    return true;
                }
            }
            "transform.scale" => {
                let prop = &mut layer.transform.scale;
                if let Some(idx) = prop
                    .keyframes()
                    .iter()
                    .position(|k| (k.time_seconds() - from_time_s).abs() <= tol)
                {
                    let mut kf = prop.keyframes()[idx].clone();
                    kf.time = new_tc;
                    prop.keyframes_mut().remove(idx);
                    prop.add_keyframe(kf);
                    return true;
                }
            }
            "transform.rotation" => {
                let prop = &mut layer.transform.rotation;
                if let Some(idx) = prop
                    .keyframes()
                    .iter()
                    .position(|k| (k.time_seconds() - from_time_s).abs() <= tol)
                {
                    let mut kf = prop.keyframes()[idx].clone();
                    kf.time = new_tc;
                    prop.keyframes_mut().remove(idx);
                    prop.add_keyframe(kf);
                    return true;
                }
            }
            "opacity" => {
                let prop = &mut layer.opacity;
                if let Some(idx) = prop
                    .keyframes()
                    .iter()
                    .position(|k| (k.time_seconds() - from_time_s).abs() <= tol)
                {
                    let mut kf = prop.keyframes()[idx].clone();
                    kf.time = new_tc;
                    prop.keyframes_mut().remove(idx);
                    prop.add_keyframe(kf);
                    return true;
                }
            }
            _ => {
                let mut moved = false;
                let _ = with_graph_scalar(layer, prop_path, |p| {
                    if let Some(idx) = p
                        .keyframes()
                        .iter()
                        .position(|k| (k.time_seconds() - from_time_s).abs() <= tol)
                    {
                        let mut kf = p.keyframes()[idx].clone();
                        kf.time = new_tc;
                        p.keyframes_mut().remove(idx);
                        p.add_keyframe(kf);
                        moved = true;
                    }
                });
                if moved {
                    return true;
                }
            }
        }
        false
    }

    /// Duplicate an effect on the specified layer.
    pub fn duplicate_layer_effect(
        &mut self,
        layer_id: &str,
        effect_id: &str,
    ) -> Result<String, String> {
        let (effect, new_id) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            let effect = layer
                .get_effect(effect_id)
                .ok_or_else(|| format!("Effect {effect_id} not found"))?
                .clone();
            let mut counter = layer.effects.len() + 1;
            let mut new_id = format!("{effect_id}_copy_{counter}");
            while layer.get_effect(&new_id).is_some() {
                counter += 1;
                new_id = format!("{effect_id}_copy_{counter}");
            }
            (effect, new_id)
        };
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mut dup_effect = effect;
        dup_effect.id = new_id.clone();
        dup_effect.name = format!("{} Copy", dup_effect.name);
        layer.add_effect(dup_effect);

        Ok(new_id)
    }

    /// Add keyframes to all spatial and opacity properties of the specified layer at the current playhead time.
    pub fn add_keyframe_to_all_transforms_at_playhead(&mut self, layer_id: &str) {
        self.checkpoint();
        let tc = self.clock.timecode();
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                // Position
                let pos = layer.transform.position.evaluate_at(&tc);
                layer.transform.position.set_animated(true);
                layer
                    .transform
                    .position
                    .add_keyframe(Keyframe::new(tc, pos));

                // Scale
                let sc = layer.transform.scale.evaluate_at(&tc);
                layer.transform.scale.set_animated(true);
                layer.transform.scale.add_keyframe(Keyframe::new(tc, sc));

                // Rotation
                let rot = layer.transform.rotation.evaluate_at(&tc);
                layer.transform.rotation.set_animated(true);
                layer
                    .transform
                    .rotation
                    .add_keyframe(Keyframe::new(tc, rot));

                // Anchor Point
                let anc = layer.transform.anchor_point.evaluate_at(&tc);
                layer.transform.anchor_point.set_animated(true);
                layer
                    .transform
                    .anchor_point
                    .add_keyframe(Keyframe::new(tc, anc));

                // Opacity
                let op = layer.opacity.evaluate_at(&tc);
                layer.opacity.set_animated(true);
                layer.opacity.add_keyframe(Keyframe::new(tc, op));
            }
        }
    }

    /// Set the solid color on a Solid layer.
    pub fn set_layer_solid_color(&mut self, layer_id: &str, color: Color) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;

        match &mut layer.source {
            LayerSource::Solid { color: c, .. } => {
                c.set_value(color);
                if c.is_animated() {
                    c.add_keyframe(Keyframe::new(current_tc, color));
                }
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Solid layer")),
        }
    }

    /// Set dimensions on a Solid layer.
    pub fn set_layer_solid_dimensions(
        &mut self,
        layer_id: &str,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        self.checkpoint();
        let was_centered = self.anchor_at_content_center(layer_id);
        let (cur_w, cur_h) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            match &layer.source {
                LayerSource::Solid {
                    width: w,
                    height: h,
                    ..
                } => (*w, *h),
                _ => return Err(format!("Layer {layer_id} is not a Solid layer")),
            }
        };
        let result = {
            let comp = self
                .active_composition_mut()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer_mut(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            match &mut layer.source {
                LayerSource::Solid {
                    width: w,
                    height: h,
                    ..
                } => {
                    *w = width.max(1);
                    *h = height.max(1);
                    Ok(())
                }
                _ => Err(format!("Layer {layer_id} is not a Solid layer")),
            }
        };
        if result.is_ok() {
            self.recenter_anchor_after_growth(
                layer_id,
                was_centered,
                Vec2::new(
                    (width.max(1) as f32 - cur_w as f32) / 2.0,
                    (height.max(1) as f32 - cur_h as f32) / 2.0,
                ),
            );
        }
        result
    }

    /// Nudge RGB components of a Solid layer's color.
    pub fn nudge_layer_solid_color(
        &mut self,
        layer_id: &str,
        dr: f32,
        dg: f32,
        db: f32,
    ) -> Result<(), String> {
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;

        match &mut layer.source {
            LayerSource::Solid { color: c, .. } => {
                c.r = (c.r + dr).clamp(0.0, 1.0);
                c.g = (c.g + dg).clamp(0.0, 1.0);
                c.b = (c.b + db).clamp(0.0, 1.0);
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Solid layer")),
        }
    }

    /// Set text content on a Text layer.
    pub fn set_layer_text(&mut self, layer_id: &str, text: &str) -> Result<(), String> {
        self.checkpoint();
        let center_snap = self.text_center_snapshot(layer_id);
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;

        let result = match &mut layer.source {
            LayerSource::Text { text: t, .. } => {
                let value = text.to_string();
                t.set_value(value.clone());
                if t.is_animated() {
                    t.add_keyframe(Keyframe::new(current_tc, value));
                }
                layer.name = if text.is_empty() {
                    "Text Layer".to_string()
                } else if text.len() > 24 {
                    format!("{}...", &text[..24])
                } else {
                    text.to_string()
                };
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        };
        if result.is_ok() {
            self.follow_text_center(layer_id, center_snap);
        }
        result
    }

    /// Set font size on a Text layer.
    pub fn set_layer_font_size(&mut self, layer_id: &str, size: f32) -> Result<(), String> {
        self.checkpoint();
        let center_snap = self.text_center_snapshot(layer_id);
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;

        let result = match &mut layer.source {
            LayerSource::Text { font_size, .. } => {
                let value = size.max(4.0);
                font_size.set_value(value);
                if font_size.is_animated() {
                    font_size.add_keyframe(Keyframe::new(current_tc, value));
                }
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        };
        if result.is_ok() {
            self.follow_text_center(layer_id, center_snap);
        }
        result
    }

    /// Nudge font size on a Text layer.
    pub fn nudge_layer_font_size(&mut self, layer_id: &str, delta: f32) -> Result<(), String> {
        let center_snap = self.text_center_snapshot(layer_id);
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;

        let result = match &mut layer.source {
            LayerSource::Text { font_size, .. } => {
                let current = font_size.value;
                font_size.set_value((current + delta).max(4.0));
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        };
        if result.is_ok() {
            self.follow_text_center(layer_id, center_snap);
        }
        result
    }

    /// Set fill color on a Text layer.
    pub fn set_layer_text_color(&mut self, layer_id: &str, color: Color) -> Result<(), String> {
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;

        match &mut layer.source {
            LayerSource::Text { fill_color, .. } => {
                fill_color.set_value(color);
                if fill_color.is_animated() {
                    fill_color.add_keyframe(Keyframe::new(current_tc, color));
                }
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set the font family on a Text layer.
    pub fn set_layer_font_family(&mut self, layer_id: &str, family: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { font_family, .. } => {
                *font_family = family.trim().to_string();
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set font weight (100..900) on a Text layer.
    pub fn set_layer_font_weight(&mut self, layer_id: &str, weight: u16) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { weight: w, .. } => {
                *w = weight.clamp(100, 900);
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Toggle faux italic on a Text layer.
    pub fn toggle_layer_italic(&mut self, layer_id: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { italic, .. } => {
                *italic = !*italic;
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Toggle all-caps on a Text layer.
    pub fn toggle_layer_caps(&mut self, layer_id: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { all_caps, .. } => {
                *all_caps = !*all_caps;
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set faux italic on a Text layer.
    pub fn set_layer_italic(&mut self, layer_id: &str, val: bool) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { italic, .. } => {
                *italic = val;
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set all-caps on a Text layer.
    pub fn set_layer_caps(&mut self, layer_id: &str, val: bool) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { all_caps, .. } => {
                *all_caps = val;
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set paragraph alignment on a Text layer.
    pub fn set_layer_text_align(
        &mut self,
        layer_id: &str,
        align: project::TextAlign,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { align: a, .. } => {
                *a = align;
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set a scalar text property (tracking / leading / stroke_width /
    /// baseline_shift / box_width / box_height) on a Text layer. Keyframe-aware.
    pub fn set_layer_text_scalar(
        &mut self,
        layer_id: &str,
        field: &str,
        v: f32,
    ) -> Result<(), String> {
        self.checkpoint();
        if !v.is_finite() {
            return Err("Non-finite value".to_string());
        }
        // Straight text ink is centered in a box that grows by the stroke
        // width on every side; a default-centered pivot follows suit.
        // (Text-on-path placement is origin-based, so it is excluded.)
        let (was_centered, old_sw) = if field == "stroke_width" {
            let info = self
                .active_composition()
                .and_then(|c| c.get_layer(layer_id))
                .and_then(|l| match &l.source {
                    LayerSource::Text {
                        stroke_width,
                        text_path,
                        ..
                    } if text_path.is_none() => Some(stroke_width.value.max(0.0)),
                    _ => None,
                });
            (
                info.is_some() && self.anchor_at_content_center(layer_id),
                info.unwrap_or(0.0),
            )
        } else {
            (false, 0.0)
        };
        let center_snap = if field == "stroke_width" {
            None
        } else {
            self.text_center_snapshot(layer_id)
        };
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let result = match &mut layer.source {
            LayerSource::Text {
                tracking,
                leading,
                stroke_width,
                baseline_shift,
                box_width,
                box_height,
                ..
            } => {
                let prop = match field {
                    "tracking" => tracking,
                    "leading" => leading,
                    "stroke_width" => stroke_width,
                    "baseline_shift" => baseline_shift,
                    "box_width" => box_width,
                    "box_height" => box_height,
                    _ => return Err(format!("Unknown text field {field}")),
                };
                let value = match field {
                    "tracking" => v.clamp(-50.0, 200.0),
                    "leading" => v.max(0.0),
                    "stroke_width" => v.clamp(0.0, 50.0),
                    "baseline_shift" => v.clamp(-500.0, 500.0),
                    _ => v.max(0.0),
                };
                prop.set_value(value);
                if prop.is_animated() {
                    prop.add_keyframe(Keyframe::new(current_tc, value));
                }
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        };
        if result.is_ok() && field == "stroke_width" {
            let new_sw = self
                .active_composition()
                .and_then(|c| c.get_layer(layer_id))
                .and_then(|l| match &l.source {
                    LayerSource::Text { stroke_width, .. } => Some(stroke_width.value.max(0.0)),
                    _ => None,
                })
                .unwrap_or(old_sw);
            let d = new_sw - old_sw;
            self.recenter_anchor_after_growth(layer_id, was_centered, Vec2::new(d, d));
        } else if result.is_ok() {
            self.follow_text_center(layer_id, center_snap);
        }
        result
    }

    /// Set faux underline on a Text layer.
    pub fn set_layer_underline(&mut self, layer_id: &str, val: bool) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { underline, .. } => {
                *underline = val;
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set small-caps mode on a Text layer.
    pub fn set_layer_small_caps(&mut self, layer_id: &str, val: bool) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { small_caps, .. } => {
                *small_caps = val;
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set superscript mode on a Text layer.
    pub fn set_layer_superscript(&mut self, layer_id: &str, val: bool) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { superscript, .. } => {
                *superscript = val;
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set subscript mode on a Text layer.
    pub fn set_layer_subscript(&mut self, layer_id: &str, val: bool) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { subscript, .. } => {
                *subscript = val;
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set stroke position on a Text layer ("center", "inside", "outside").
    pub fn set_layer_stroke_position(
        &mut self,
        layer_id: &str,
        pos: impl Into<String>,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text {
                stroke_position, ..
            } => {
                *stroke_position = pos.into();
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set paint order on a Text layer ("fill_over_stroke", "stroke_over_fill").
    pub fn set_layer_paint_order(
        &mut self,
        layer_id: &str,
        order: impl Into<String>,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { paint_order, .. } => {
                *paint_order = order.into();
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set vertical alignment on a Text layer ("top", "middle", "bottom").
    pub fn set_layer_vertical_align(
        &mut self,
        layer_id: &str,
        align: impl Into<String>,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { vertical_align, .. } => {
                *vertical_align = align.into();
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set stroke color on a Text layer.
    pub fn set_layer_stroke_color(&mut self, layer_id: &str, color: Color) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Text { stroke_color, .. } => {
                stroke_color.set_value(color);
                if stroke_color.is_animated() {
                    stroke_color.add_keyframe(Keyframe::new(current_tc, color));
                }
                Ok(())
            }
            _ => Err(format!("Layer {layer_id} is not a Text layer")),
        }
    }

    /// Set dimensions and corner radius on a Rectangle shape layer.
    pub fn set_layer_rect_dimensions(
        &mut self,
        layer_id: &str,
        width: f32,
        height: f32,
        corner_radius: f32,
    ) -> Result<(), String> {
        self.checkpoint();
        let was_centered = self.anchor_at_content_center(layer_id);
        let (cur_w, cur_h) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            match &layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Rectangle {
                            width: w,
                            height: h,
                            ..
                        },
                } => (w.value, h.value),
                _ => return Err(format!("Layer {layer_id} is not a Rectangle shape layer")),
            }
        };
        let result = {
            let comp = self
                .active_composition_mut()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer_mut(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            match &mut layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Rectangle {
                            width: w,
                            height: h,
                            corner_radius: cr,
                            ..
                        },
                } => {
                    w.set_value(width.max(1.0));
                    h.set_value(height.max(1.0));
                    cr.set_value(corner_radius.max(0.0));
                    Ok(())
                }
                _ => Err(format!("Layer {layer_id} is not a Rectangle shape layer")),
            }
        };
        if result.is_ok() {
            self.recenter_anchor_after_growth(
                layer_id,
                was_centered,
                Vec2::new(
                    (width.max(1.0) - cur_w) / 2.0,
                    (height.max(1.0) - cur_h) / 2.0,
                ),
            );
        }
        result
    }

    /// Nudge dimensions and corner radius on a Rectangle shape layer.
    pub fn nudge_layer_rect_dimensions(
        &mut self,
        layer_id: &str,
        dw: f32,
        dh: f32,
        dcr: f32,
    ) -> Result<(), String> {
        let was_centered = self.anchor_at_content_center(layer_id);
        let (cur_w, cur_h) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Rectangle { width, height, .. },
                } => (width.value, height.value),
                _ => return Err(format!("Layer {layer_id} is not a Rectangle shape layer")),
            }
        };
        let result = {
            let comp = self
                .active_composition_mut()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer_mut(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            match &mut layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Rectangle {
                            width: w,
                            height: h,
                            corner_radius: cr,
                            ..
                        },
                } => {
                    let cur_cr = cr.value;
                    w.set_value((cur_w + dw).max(1.0));
                    h.set_value((cur_h + dh).max(1.0));
                    cr.set_value((cur_cr + dcr).max(0.0));
                    Ok(())
                }
                _ => Err(format!("Layer {layer_id} is not a Rectangle shape layer")),
            }
        };
        if result.is_ok() {
            let (new_w, new_h) = self
                .active_composition()
                .and_then(|c| c.get_layer(layer_id))
                .map(|l| match &l.source {
                    LayerSource::Shape {
                        shape_type: ShapeType::Rectangle { width, height, .. },
                    } => (width.value, height.value),
                    _ => (cur_w, cur_h),
                })
                .unwrap_or((cur_w, cur_h));
            self.recenter_anchor_after_growth(
                layer_id,
                was_centered,
                Vec2::new((new_w - cur_w) / 2.0, (new_h - cur_h) / 2.0),
            );
        }
        result
    }

    /// Set radii on an Ellipse shape layer.
    pub fn set_layer_ellipse_radii(
        &mut self,
        layer_id: &str,
        radius_x: f32,
        radius_y: f32,
    ) -> Result<(), String> {
        self.checkpoint();
        let was_centered = self.anchor_at_content_center(layer_id);
        let (cur_rx, cur_ry) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            match &layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Ellipse {
                            radius_x: rx,
                            radius_y: ry,
                            ..
                        },
                } => (rx.value, ry.value),
                _ => return Err(format!("Layer {layer_id} is not an Ellipse shape layer")),
            }
        };
        let result = {
            let comp = self
                .active_composition_mut()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer_mut(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            match &mut layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Ellipse {
                            radius_x: rx,
                            radius_y: ry,
                            ..
                        },
                } => {
                    rx.set_value(radius_x.max(1.0));
                    ry.set_value(radius_y.max(1.0));
                    Ok(())
                }
                _ => Err(format!("Layer {layer_id} is not an Ellipse shape layer")),
            }
        };
        if result.is_ok() {
            self.recenter_anchor_after_growth(
                layer_id,
                was_centered,
                Vec2::new(radius_x.max(1.0) - cur_rx, radius_y.max(1.0) - cur_ry),
            );
        }
        result
    }

    /// Nudge radii on an Ellipse shape layer.
    pub fn nudge_layer_ellipse_radii(
        &mut self,
        layer_id: &str,
        drx: f32,
        dry: f32,
    ) -> Result<(), String> {
        let was_centered = self.anchor_at_content_center(layer_id);
        let (cur_rx, cur_ry) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            match &layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Ellipse {
                            radius_x, radius_y, ..
                        },
                } => (radius_x.value, radius_y.value),
                _ => return Err(format!("Layer {layer_id} is not an Ellipse shape layer")),
            }
        };
        let result = {
            let comp = self
                .active_composition_mut()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer_mut(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            match &mut layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Ellipse {
                            radius_x: rx,
                            radius_y: ry,
                            ..
                        },
                } => {
                    rx.set_value((cur_rx + drx).max(1.0));
                    ry.set_value((cur_ry + dry).max(1.0));
                    Ok(())
                }
                _ => Err(format!("Layer {layer_id} is not an Ellipse shape layer")),
            }
        };
        if result.is_ok() {
            let (new_rx, new_ry) = self
                .active_composition()
                .and_then(|c| c.get_layer(layer_id))
                .map(|l| match &l.source {
                    LayerSource::Shape {
                        shape_type:
                            ShapeType::Ellipse {
                                radius_x, radius_y, ..
                            },
                    } => (radius_x.value, radius_y.value),
                    _ => (cur_rx, cur_ry),
                })
                .unwrap_or((cur_rx, cur_ry));
            // Radius delta is exactly the drawn-center delta.
            self.recenter_anchor_after_growth(
                layer_id,
                was_centered,
                Vec2::new(new_rx - cur_rx, new_ry - cur_ry),
            );
        }
        result
    }

    /// Trim layer In-Point to `in_point`.
    pub fn trim_layer_in_point(
        &mut self,
        layer_id: &str,
        in_point: TimeCode,
    ) -> Result<(), String> {
        let (fps, current_frames, clamped_frames) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            let max_in_frames = layer.out_point.frames() - 1;
            (
                comp.frame_rate,
                layer.in_point.frames(),
                in_point.frames().max(0).min(max_in_frames),
            )
        };
        if clamped_frames == current_frames {
            return Ok(());
        }
        self.checkpoint();
        let comp = self.active_composition_mut().unwrap();
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        layer.in_point = TimeCode::from_frames(clamped_frames, fps);
        Ok(())
    }

    /// Trim layer Out-Point to `out_point`.
    pub fn trim_layer_out_point(
        &mut self,
        layer_id: &str,
        out_point: TimeCode,
    ) -> Result<(), String> {
        let (fps, current_frames, clamped_frames) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            let min_out_frames = layer.in_point.frames() + 1;
            (
                comp.frame_rate,
                layer.out_point.frames(),
                out_point
                    .frames()
                    .max(min_out_frames)
                    .min(comp.duration.frames()),
            )
        };
        if clamped_frames == current_frames {
            return Ok(());
        }
        self.checkpoint();
        let comp = self.active_composition_mut().unwrap();
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        layer.out_point = TimeCode::from_frames(clamped_frames, fps);
        Ok(())
    }

    /// Nudge layer In-Point by `delta_frames`.
    pub fn nudge_layer_in_point(
        &mut self,
        layer_id: &str,
        delta_frames: i64,
    ) -> Result<(), String> {
        // Per-tick trim nudges share the trim-start checkpoint (no spam).
        let (current_in, fps) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            (layer.in_point, comp.frame_rate)
        };
        let new_tc = TimeCode::from_frames(current_in.frames() + delta_frames, fps);
        self.trim_layer_in_point(layer_id, new_tc)
    }

    /// Nudge layer Out-Point by `delta_frames`.
    pub fn nudge_layer_out_point(
        &mut self,
        layer_id: &str,
        delta_frames: i64,
    ) -> Result<(), String> {
        // Per-tick trim nudges share the trim-start checkpoint (no spam).
        let (current_out, fps) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            (layer.out_point, comp.frame_rate)
        };
        let new_tc = TimeCode::from_frames(current_out.frames() + delta_frames, fps);
        self.trim_layer_out_point(layer_id, new_tc)
    }

    /// Move/slip the entire layer strip forward or backward in time by `delta_frames`,
    /// keeping its duration constant.
    pub fn slip_layer(&mut self, layer_id: &str, delta_frames: i64) -> Result<(), String> {
        let (fps, current_in, current_out, new_in, new_out) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            let duration_frames = layer.out_point.frames() - layer.in_point.frames();
            let mut new_in = layer.in_point.frames() + delta_frames;
            let mut new_out = layer.out_point.frames() + delta_frames;
            if new_in < 0 {
                new_in = 0;
                new_out = duration_frames;
            }
            if new_out > comp.duration.frames() {
                new_out = comp.duration.frames();
                new_in = (new_out - duration_frames).max(0);
            }
            (
                comp.frame_rate,
                layer.in_point.frames(),
                layer.out_point.frames(),
                new_in,
                new_out,
            )
        };
        if new_in == current_in && new_out == current_out {
            return Ok(());
        }
        self.checkpoint();
        let comp = self.active_composition_mut().unwrap();
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        layer.in_point = TimeCode::from_frames(new_in, fps);
        layer.out_point = TimeCode::from_frames(new_out, fps);
        Ok(())
    }

    /// After Effects shortcut `[`: Trim selected layer In-Point to the current playhead position.
    pub fn trim_selected_layer_in_to_playhead(&mut self) -> Result<(), String> {
        let sel_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;
        let current_tc = self.clock.timecode();
        self.trim_layer_in_point(&sel_id, current_tc)
    }

    /// After Effects shortcut `]`: Trim selected layer Out-Point to the current playhead position.
    pub fn trim_selected_layer_out_to_playhead(&mut self) -> Result<(), String> {
        let sel_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;
        let current_tc = self.clock.timecode();
        self.trim_layer_out_point(&sel_id, current_tc)
    }

    /// Reset layer duration to span the full composition duration.
    pub fn reset_layer_duration_to_comp(&mut self, layer_id: &str) -> Result<(), String> {
        let (fps, comp_dur) = match self.active_composition() {
            Some(c) => (c.frame_rate, c.duration),
            None => return Err("No active composition".to_string()),
        };
        let already_full = self
            .active_composition()
            .and_then(|c| c.get_layer(layer_id))
            .map(|l| l.in_point == TimeCode::zero(fps) && l.out_point == comp_dur)
            .unwrap_or(false);
        if already_full {
            return Ok(());
        }
        self.checkpoint();
        let comp = self.active_composition_mut().unwrap();
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;

        layer.in_point = TimeCode::zero(fps);
        layer.out_point = comp_dur;
        Ok(())
    }
}
