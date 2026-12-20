// Split from state.rs (Phase 3): EditorState impl part.
use super::*;

impl EditorState {
    /// Set a timeline row to an absolute value (typed entry). Returns false
    /// for unknown keys or missing layers/effects.
    pub fn set_timeline_value(&mut self, layer_id: &str, key: &str, v: f32) -> bool {
        if !v.is_finite() {
            return false;
        }
        let lid = layer_id.to_string();
        match key {
            "anchor_x" | "anchor_y" | "pos_x" | "pos_y" => {
                let (cx0, cy0) = match self.timeline_current_value(&lid, key) {
                    Some(cur) => {
                        let other = match key {
                            "anchor_x" => {
                                self.timeline_current_value(&lid, "anchor_y").unwrap_or(0.0)
                            }
                            "anchor_y" => {
                                self.timeline_current_value(&lid, "anchor_x").unwrap_or(0.0)
                            }
                            "pos_x" => self.timeline_current_value(&lid, "pos_y").unwrap_or(0.0),
                            _ => self.timeline_current_value(&lid, "pos_x").unwrap_or(0.0),
                        };
                        if key.ends_with("_x") {
                            (cur, other)
                        } else {
                            (other, cur)
                        }
                    }
                    None => return false,
                };
                match key {
                    "anchor_x" => self.nudge_layer_anchor(&lid, v - cx0, 0.0),
                    "anchor_y" => self.nudge_layer_anchor(&lid, 0.0, v - cy0),
                    "pos_x" => self.nudge_layer_position(&lid, v - cx0, 0.0),
                    _ => self.nudge_layer_position(&lid, 0.0, v - cy0),
                }
                true
            }
            "scale_x" | "scale_y" => {
                let cur = match self.timeline_current_value(&lid, key) {
                    Some(c) => c,
                    None => return false,
                };
                if key == "scale_x" {
                    self.nudge_layer_scale(&lid, v - cur, 0.0);
                } else {
                    self.nudge_layer_scale(&lid, 0.0, v - cur);
                }
                true
            }
            "rotation" | "rot_x" | "rot_y" | "pos_z" | "anchor_z" => {
                let cur = match self.timeline_current_value(&lid, key) {
                    Some(c) => c,
                    None => return false,
                };
                let delta = v - cur;
                match key {
                    "rotation" => self.nudge_layer_rotation(&lid, delta),
                    "rot_x" => self.nudge_layer_rotation_x(&lid, delta),
                    "rot_y" => self.nudge_layer_rotation_y(&lid, delta),
                    "pos_z" => self.nudge_layer_position_z(&lid, delta),
                    _ => self.nudge_layer_anchor_z(&lid, delta),
                }
                true
            }
            "opacity" => {
                let cur = match self.timeline_current_value(&lid, key) {
                    Some(c) => c,
                    None => return false,
                };
                self.nudge_layer_opacity(&lid, v - cur);
                true
            }
            _ => {
                if let Some(rest) = key.strip_prefix("fx:") {
                    let parts: Vec<&str> = rest.split(':').collect();
                    if parts.len() < 2 {
                        return false;
                    }
                    let cur = match self.timeline_current_value(&lid, key) {
                        Some(c) => c,
                        None => return false,
                    };
                    self.nudge_layer_effect_param(&lid, parts[0], parts[1], v - cur)
                        .is_ok()
                } else if let Some(rest) = key.strip_prefix("mask:") {
                    let parts: Vec<&str> = rest.split(':').collect();
                    if parts.len() < 2 {
                        return false;
                    }
                    let cur = match self.timeline_current_value(&lid, key) {
                        Some(c) => c,
                        None => return false,
                    };
                    self.nudge_mask_param(&lid, parts[0], parts[1], v - cur)
                        .is_ok()
                } else {
                    false
                }
            }
        }
    }

    /// Toggle stopwatch / animation status for a property path on the specified layer.
    /// Stopwatch toggle for an optional gradient slot: clears keys when
    /// animated, seeds a keyframe on the current value, or inserts a
    /// default gradient + keyframe when empty.
    pub(super) fn toggle_gradient_animation(
        slot: &mut Option<Property<FillGradient>>,
        tc: TimeCode,
    ) {
        match slot {
            Some(prop) if prop.is_animated() => prop.clear_keyframes(),
            Some(prop) => {
                let v = prop.value.clone();
                prop.add_keyframe(Keyframe::new(tc, v));
            }
            None => {
                let mut prop = Property::new(
                    "Gradient",
                    FillGradient::two_color(Color::WHITE, Color::BLACK, 90.0),
                );
                prop.add_keyframe(Keyframe::new(tc, prop.value.clone()));
                *slot = Some(prop);
            }
        }
    }

    /// Diamond toggle for an optional gradient slot at the playhead.
    pub(super) fn toggle_gradient_keyframe(
        slot: &mut Option<Property<FillGradient>>,
        tc: TimeCode,
    ) {
        let prop = slot.get_or_insert_with(|| {
            Property::new(
                "Gradient",
                FillGradient::two_color(Color::WHITE, Color::BLACK, 90.0),
            )
        });
        let v = if prop.is_animated() {
            prop.evaluate_at(&tc)
        } else {
            prop.value.clone()
        };
        prop.toggle_keyframe(tc, v);
    }

    /// In After Effects:
    /// - If toggled ON: records an initial keyframe at the current playback time with the current value.
    /// - If toggled OFF: clears all keyframes on the property.
    pub fn toggle_layer_property_animation(&mut self, layer_id: &str, prop_path: &str) {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = match self.active_composition_mut() {
            Some(c) => c,
            None => return,
        };
        let layer = match comp.get_layer_mut(layer_id) {
            Some(l) => l,
            None => return,
        };

        match prop_path {
            "transform.anchor_point" => {
                if layer.transform.anchor_point.is_animated() {
                    layer.transform.anchor_point.clear_keyframes();
                } else {
                    let val = layer.transform.anchor_point.value;
                    layer
                        .transform
                        .anchor_point
                        .add_keyframe(Keyframe::new(current_tc, val));
                }
            }
            "transform.position" => {
                if layer.transform.position.is_animated() {
                    layer.transform.position.clear_keyframes();
                } else {
                    let val = layer.transform.position.value;
                    layer
                        .transform
                        .position
                        .add_keyframe(Keyframe::new(current_tc, val));
                }
            }
            "transform.scale" => {
                if layer.transform.scale.is_animated() {
                    layer.transform.scale.clear_keyframes();
                } else {
                    let val = layer.transform.scale.value;
                    layer
                        .transform
                        .scale
                        .add_keyframe(Keyframe::new(current_tc, val));
                }
            }
            "transform.rotation" => {
                if layer.transform.rotation.is_animated() {
                    layer.transform.rotation.clear_keyframes();
                } else {
                    let val = layer.transform.rotation.value;
                    layer
                        .transform
                        .rotation
                        .add_keyframe(Keyframe::new(current_tc, val));
                }
            }
            "transform.position_z"
            | "transform.anchor_z"
            | "transform.rotation_x"
            | "transform.rotation_y" => {
                let prop = match prop_path {
                    "transform.position_z" => &mut layer.transform.position_z,
                    "transform.anchor_z" => &mut layer.transform.anchor_z,
                    "transform.rotation_x" => &mut layer.transform.rotation_x,
                    _ => &mut layer.transform.rotation_y,
                };
                if prop.is_animated() {
                    prop.clear_keyframes();
                } else {
                    let val = prop.value;
                    prop.add_keyframe(Keyframe::new(current_tc, val));
                }
            }
            "opacity" => {
                if layer.opacity.is_animated() {
                    layer.opacity.clear_keyframes();
                } else {
                    let val = layer.opacity.value;
                    layer.opacity.add_keyframe(Keyframe::new(current_tc, val));
                }
            }
            "text.source" => {
                if let LayerSource::Text { text, .. } = &mut layer.source {
                    if text.is_animated() {
                        text.clear_keyframes();
                    } else {
                        text.add_keyframe(Keyframe::new(current_tc, text.value.clone()));
                    }
                }
            }
            "text.font_size" => {
                if let LayerSource::Text { font_size, .. } = &mut layer.source {
                    if font_size.is_animated() {
                        font_size.clear_keyframes();
                    } else {
                        font_size.add_keyframe(Keyframe::new(current_tc, font_size.value));
                    }
                }
            }
            "text.tracking" => {
                if let LayerSource::Text { tracking, .. } = &mut layer.source {
                    if tracking.is_animated() {
                        tracking.clear_keyframes();
                    } else {
                        tracking.add_keyframe(Keyframe::new(current_tc, tracking.value));
                    }
                }
            }
            "text.leading" => {
                if let LayerSource::Text { leading, .. } = &mut layer.source {
                    if leading.is_animated() {
                        leading.clear_keyframes();
                    } else {
                        leading.add_keyframe(Keyframe::new(current_tc, leading.value));
                    }
                }
            }
            "text.stroke_width" => {
                if let LayerSource::Text { stroke_width, .. } = &mut layer.source {
                    if stroke_width.is_animated() {
                        stroke_width.clear_keyframes();
                    } else {
                        stroke_width.add_keyframe(Keyframe::new(current_tc, stroke_width.value));
                    }
                }
            }
            "text.baseline_shift" => {
                if let LayerSource::Text { baseline_shift, .. } = &mut layer.source {
                    if baseline_shift.is_animated() {
                        baseline_shift.clear_keyframes();
                    } else {
                        baseline_shift
                            .add_keyframe(Keyframe::new(current_tc, baseline_shift.value));
                    }
                }
            }
            "text.box_width" => {
                if let LayerSource::Text { box_width, .. } = &mut layer.source {
                    if box_width.is_animated() {
                        box_width.clear_keyframes();
                    } else {
                        box_width.add_keyframe(Keyframe::new(current_tc, box_width.value));
                    }
                }
            }
            "text.fill_color" => {
                if let LayerSource::Text { fill_color, .. } = &mut layer.source {
                    if fill_color.is_animated() {
                        fill_color.clear_keyframes();
                    } else {
                        fill_color.add_keyframe(Keyframe::new(current_tc, fill_color.value));
                    }
                }
            }
            "text.stroke_color" => {
                if let LayerSource::Text { stroke_color, .. } = &mut layer.source {
                    if stroke_color.is_animated() {
                        stroke_color.clear_keyframes();
                    } else {
                        stroke_color.add_keyframe(Keyframe::new(current_tc, stroke_color.value));
                    }
                }
            }
            "solid.color" => {
                if let LayerSource::Solid { color, .. } = &mut layer.source {
                    if color.is_animated() {
                        color.clear_keyframes();
                    } else {
                        color.add_keyframe(Keyframe::new(current_tc, color.value));
                    }
                }
            }
            "shape.fill" => {
                if let LayerSource::Shape { shape_type } = &mut layer.source {
                    let fill = match shape_type {
                        ShapeType::Rectangle { fill, .. }
                        | ShapeType::Ellipse { fill, .. }
                        | ShapeType::Path { fill, .. } => fill,
                    };
                    if fill.is_animated() {
                        fill.clear_keyframes();
                    } else {
                        let v = fill.value;
                        fill.add_keyframe(Keyframe::new(current_tc, v));
                    }
                }
            }
            "solid.gradient" => {
                if let LayerSource::Solid { fill_gradient, .. } = &mut layer.source {
                    Self::toggle_gradient_animation(fill_gradient, current_tc);
                }
            }
            "shape.gradient" => {
                if let LayerSource::Shape { shape_type } = &mut layer.source {
                    let slot = match shape_type {
                        ShapeType::Rectangle { fill_gradient, .. }
                        | ShapeType::Ellipse { fill_gradient, .. }
                        | ShapeType::Path { fill_gradient, .. } => fill_gradient,
                    };
                    Self::toggle_gradient_animation(slot, current_tc);
                }
            }
            "text.fill_gradient" => {
                if let LayerSource::Text { fill_gradient, .. } = &mut layer.source {
                    Self::toggle_gradient_animation(fill_gradient, current_tc);
                }
            }
            "text.stroke_gradient" => {
                if let LayerSource::Text {
                    stroke_gradient, ..
                } = &mut layer.source
                {
                    Self::toggle_gradient_animation(stroke_gradient, current_tc);
                }
            }
            "shape.rect_width" => {
                if let LayerSource::Shape {
                    shape_type: project::ShapeType::Rectangle { width, .. },
                } = &mut layer.source
                {
                    if width.is_animated() {
                        width.clear_keyframes();
                    } else {
                        let val = width.value;
                        width.add_keyframe(Keyframe::new(current_tc, val));
                    }
                }
            }
            "shape.rect_height" => {
                if let LayerSource::Shape {
                    shape_type: project::ShapeType::Rectangle { height, .. },
                } = &mut layer.source
                {
                    if height.is_animated() {
                        height.clear_keyframes();
                    } else {
                        let val = height.value;
                        height.add_keyframe(Keyframe::new(current_tc, val));
                    }
                }
            }
            "shape.corner_radius" => {
                if let LayerSource::Shape {
                    shape_type: project::ShapeType::Rectangle { corner_radius, .. },
                } = &mut layer.source
                {
                    if corner_radius.is_animated() {
                        corner_radius.clear_keyframes();
                    } else {
                        let val = corner_radius.value;
                        corner_radius.add_keyframe(Keyframe::new(current_tc, val));
                    }
                }
            }
            "shape.ellipse_rx" => {
                if let LayerSource::Shape {
                    shape_type: project::ShapeType::Ellipse { radius_x, .. },
                } = &mut layer.source
                {
                    if radius_x.is_animated() {
                        radius_x.clear_keyframes();
                    } else {
                        let val = radius_x.value;
                        radius_x.add_keyframe(Keyframe::new(current_tc, val));
                    }
                }
            }
            "shape.ellipse_ry" => {
                if let LayerSource::Shape {
                    shape_type: project::ShapeType::Ellipse { radius_y, .. },
                } = &mut layer.source
                {
                    if radius_y.is_animated() {
                        radius_y.clear_keyframes();
                    } else {
                        let val = radius_y.value;
                        radius_y.add_keyframe(Keyframe::new(current_tc, val));
                    }
                }
            }
            "shape.stroke_width" => {
                if let LayerSource::Shape { shape_type } = &mut layer.source {
                    let prop = match shape_type {
                        project::ShapeType::Rectangle { stroke_width, .. }
                        | project::ShapeType::Ellipse { stroke_width, .. }
                        | project::ShapeType::Path { stroke_width, .. } => stroke_width,
                    };
                    if prop.is_animated() {
                        prop.clear_keyframes();
                    } else {
                        let val = prop.value;
                        prop.add_keyframe(Keyframe::new(current_tc, val));
                    }
                }
            }
            "shape.dash" | "shape.dash_gap" | "shape.dash_offset" => {
                if let LayerSource::Shape { shape_type } = &mut layer.source {
                    let prop = match (shape_type, prop_path) {
                        (project::ShapeType::Rectangle { dash, .. }, "shape.dash")
                        | (project::ShapeType::Ellipse { dash, .. }, "shape.dash")
                        | (project::ShapeType::Path { dash, .. }, "shape.dash") => Some(dash),
                        (project::ShapeType::Rectangle { dash_gap, .. }, "shape.dash_gap")
                        | (project::ShapeType::Ellipse { dash_gap, .. }, "shape.dash_gap")
                        | (project::ShapeType::Path { dash_gap, .. }, "shape.dash_gap") => {
                            Some(dash_gap)
                        }
                        (
                            project::ShapeType::Rectangle { dash_offset, .. },
                            "shape.dash_offset",
                        )
                        | (project::ShapeType::Ellipse { dash_offset, .. }, "shape.dash_offset")
                        | (project::ShapeType::Path { dash_offset, .. }, "shape.dash_offset") => {
                            Some(dash_offset)
                        }
                        _ => None,
                    };
                    if let Some(p) = prop {
                        if p.is_animated() {
                            p.clear_keyframes();
                        } else {
                            let val = p.value;
                            p.add_keyframe(Keyframe::new(current_tc, val));
                        }
                    }
                }
            }
            _ => {
                if let Some(rest) = prop_path.strip_prefix("effect:") {
                    let parts: Vec<&str> = rest.splitn(2, ':').collect();
                    if parts.len() == 2 {
                        let fx_id = parts[0];
                        let param_name = parts[1];
                        if let Some(fx) = layer.get_effect_mut(fx_id) {
                            if let Some(prop) = fx.get_param_property_mut(param_name) {
                                if prop.is_animated() {
                                    prop.clear_keyframes();
                                } else {
                                    let val = prop.value;
                                    prop.add_keyframe(Keyframe::new(current_tc, val));
                                }
                            } else if let Some(prop) = fx.get_color_property_mut(param_name) {
                                if prop.is_animated() {
                                    prop.clear_keyframes();
                                } else {
                                    let val = prop.value;
                                    prop.add_keyframe(Keyframe::new(current_tc, val));
                                }
                            } else if let Some(prop) = fx.get_bool_property_mut(param_name) {
                                if prop.is_animated() {
                                    prop.clear_keyframes();
                                } else {
                                    let val = prop.value;
                                    prop.add_keyframe(Keyframe::new(current_tc, val));
                                }
                            }
                        }
                    }
                } else if let Some(rest) = prop_path.strip_prefix("mask:") {
                    let parts: Vec<&str> = rest.splitn(2, ':').collect();
                    if parts.len() == 2 {
                        let mask_id = parts[0];
                        let param_name = parts[1];
                        if param_name == "path" {
                            if let Some(mask) = layer.get_mask_mut(mask_id) {
                                if mask.path.is_animated() {
                                    mask.path.clear_keyframes();
                                } else {
                                    let val = mask.path.value.clone();
                                    mask.path.add_keyframe(Keyframe::new(current_tc, val));
                                }
                            }
                        } else if let Some(mask) = layer.get_mask_mut(mask_id) {
                            if let Some(prop) = mask.get_param_property_mut(param_name) {
                                if prop.is_animated() {
                                    prop.clear_keyframes();
                                } else {
                                    let val = prop.value;
                                    prop.add_keyframe(Keyframe::new(current_tc, val));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Add a keyframe at an absolute time (value sampled from the track).
    pub fn add_graph_keyframe(&mut self, layer_id: &str, path: &str, t_s: f64) -> bool {
        self.checkpoint();
        let (fps, current) = match self.active_composition() {
            Some(c) => match self.evaluate_graph_param(layer_id, path, t_s) {
                Some(v) => (c.frame_rate, v),
                None => return false,
            },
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
        let tc = TimeCode::from_seconds(t_s.max(0.0), fps);
        let (base, comp_sfx) = match split_graph_path(path) {
            Some(v) => v,
            None => return false,
        };
        let axis = comp_sfx.unwrap_or(0);
        match base {
            "transform.anchor_point" | "transform.position" | "transform.scale" => {
                let prop = match base {
                    "transform.anchor_point" => &mut layer.transform.anchor_point,
                    "transform.position" => &mut layer.transform.position,
                    _ => &mut layer.transform.scale,
                };
                // Full Vec2 from the evaluated track, with the graphed
                // component pinned to the sampled value.
                let full = if prop.is_animated() {
                    prop.evaluate_at(&tc)
                } else {
                    prop.value
                };
                let v = if axis == 0 {
                    Vec2::new(current, full.y)
                } else {
                    Vec2::new(full.x, current)
                };
                prop.add_keyframe(Keyframe::new(tc, v));
                true
            }
            _ => {
                let mut done = false;
                match with_graph_scalar(layer, path, |p| {
                    p.add_keyframe(Keyframe::new(tc, current));
                    done = true;
                }) {
                    Some(_) => done,

                    None => false,
                }
            }
        }
    }

    /// Delete the keyframe near an absolute time.
    pub fn remove_graph_keyframe(&mut self, layer_id: &str, path: &str, at_s: f64) -> bool {
        self.checkpoint();
        self.remove_graph_keyframe_inner(layer_id, path, at_s)
    }

    /// Delete a marquee selection in one undo step. Returns keys removed.
    pub fn remove_graph_keys(&mut self, keys: &[(String, String, f64)]) -> usize {
        if keys.is_empty() {
            return 0;
        }
        self.checkpoint();
        let mut removed = 0;
        for (layer_id, path, at_s) in keys {
            if self.remove_graph_keyframe_inner(layer_id, path, *at_s) {
                removed += 1;
            }
        }
        removed
    }

    /// Keyframe times for one graph path (marquee hit-testing in lanes).
    /// A Vec2 base without component unions both axes (lane rows show the
    /// union); component paths stay exact.
    pub fn graph_key_times(&self, layer_id: &str, path: &str) -> Vec<f64> {
        let comp = match self.active_composition() {
            Some(c) => c,
            None => return Vec::new(),
        };
        let layer = match comp.get_layer(layer_id) {
            Some(l) => l,
            None => return Vec::new(),
        };
        let (base, comp_sfx) = match split_graph_path(path) {
            Some(v) => v,
            None => return Vec::new(),
        };
        if comp_sfx.is_none()
            && matches!(
                base,
                "transform.anchor_point" | "transform.position" | "transform.scale"
            )
        {
            let mut ts = self.graph_key_times(layer_id, &format!("{base}.x"));
            ts.extend(self.graph_key_times(layer_id, &format!("{base}.y")));
            ts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            ts.dedup();
            return ts;
        }
        graph_prop_read(layer, path)
            .map(|(keys, _)| keys.iter().map(|k| k.t).collect())
            .unwrap_or_default()
    }

    pub(super) fn remove_graph_keyframe_inner(
        &mut self,
        layer_id: &str,
        path: &str,
        at_s: f64,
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
        let tc = TimeCode::from_seconds(at_s.max(0.0), fps);
        let (base, _) = match split_graph_path(path) {
            Some(v) => v,
            None => return false,
        };

        match base {
            "transform.anchor_point" => layer
                .transform
                .anchor_point
                .remove_keyframe_at(&tc)
                .is_some(),
            "transform.position" => layer.transform.position.remove_keyframe_at(&tc).is_some(),
            "transform.scale" => layer.transform.scale.remove_keyframe_at(&tc).is_some(),
            _ => {
                let mut done = false;
                match with_graph_scalar(layer, path, |p| {
                    done = p.remove_keyframe_at(&tc).is_some();
                }) {
                    Some(_) => done,
                    None => false,
                }
            }
        }
    }

    /// Cycle a keyframe's interpolation Linear -> Bezier -> Hold.
    /// Set one graph key's interpolation directly (context-menu counterpart
    /// to `cycle_graph_key_interp`: Linear / Bezier / Hold apply to the
    /// targeted key only).
    pub fn set_graph_key_interp(
        &mut self,
        layer_id: &str,
        path: &str,
        at_s: f64,
        interp: KeyframeInterpolation,
    ) -> bool {
        self.checkpoint();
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
        edit_graph_keyframe(layer, path, at_s, tol, |i, _, _| {
            *i = interp;
        })
    }

    pub fn cycle_graph_key_interp(&mut self, layer_id: &str, path: &str, at_s: f64) -> bool {
        self.checkpoint();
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
        edit_graph_keyframe(layer, path, at_s, tol, |interp, _, _| {
            *interp = match interp {
                KeyframeInterpolation::Linear => KeyframeInterpolation::Bezier,
                KeyframeInterpolation::Bezier => KeyframeInterpolation::Hold,
                KeyframeInterpolation::Hold => KeyframeInterpolation::Linear,
            };
        })
    }

    /// Set one graph key's interpolation from the spline bottom bar
    /// (Linear / Ease In / Ease Out / Hold apply to the selected key only).
    pub fn set_graph_key_easing(
        &mut self,
        layer_id: &str,
        path: &str,
        at_s: f64,
        ease: KeyEase,
    ) -> bool {
        self.checkpoint();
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
        edit_graph_keyframe(
            layer,
            path,
            at_s,
            tol,
            |interp, in_tan, out_tan| match ease {
                KeyEase::Linear => {
                    *interp = KeyframeInterpolation::Linear;
                    *out_tan = Some(KeyframeTangent::linear_out());
                    *in_tan = Some(KeyframeTangent::linear_in());
                }
                KeyEase::EaseIn => {
                    *interp = KeyframeInterpolation::Bezier;
                    *out_tan = Some(KeyframeTangent::ease_in_out());
                    *in_tan = Some(KeyframeTangent::ease_in_in());
                }
                KeyEase::EaseOut => {
                    *interp = KeyframeInterpolation::Bezier;
                    *out_tan = Some(KeyframeTangent::ease_out_out());
                    *in_tan = Some(KeyframeTangent::ease_out_in());
                }
                KeyEase::Hold => {
                    *interp = KeyframeInterpolation::Hold;
                    *in_tan = None;
                    *out_tan = None;
                }
            },
        )
    }

    /// Set bezier tangents on a keyframe (forces Bezier interpolation).
    /// One undo step.
    pub fn set_graph_key_tangents(
        &mut self,
        layer_id: &str,
        path: &str,
        at_s: f64,
        in_tan: Option<(f32, f32)>,
        out_tan: Option<(f32, f32)>,
    ) -> bool {
        self.checkpoint();
        self.set_graph_key_tangents_live(layer_id, path, at_s, in_tan, out_tan)
    }

    /// Live tangent write without a checkpoint (handle drags; the caller
    /// checkpoints once on drag start).
    pub fn set_graph_key_tangents_live(
        &mut self,
        layer_id: &str,
        path: &str,
        at_s: f64,
        in_tan: Option<(f32, f32)>,
        out_tan: Option<(f32, f32)>,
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
        let apply = |interp: &mut KeyframeInterpolation,
                     it: &mut Option<KeyframeTangent>,
                     ot: &mut Option<KeyframeTangent>| {
            *interp = KeyframeInterpolation::Bezier;
            if let Some((x, y)) = in_tan {
                *it = Some(KeyframeTangent::new(x, y));
            }
            if let Some((x, y)) = out_tan {
                *ot = Some(KeyframeTangent::new(x, y));
            }
        };
        let (base, _) = match split_graph_path(path) {
            Some(v) => v,
            None => return false,
        };
        match base {
            "transform.anchor_point" => {
                let kfs = layer.transform.anchor_point.keyframes_mut();
                let kf = match kfs
                    .iter_mut()
                    .find(|k| (k.time_seconds() - at_s).abs() <= tol)
                {
                    Some(k) => k,
                    None => return false,
                };
                apply(
                    &mut kf.interpolation,
                    &mut kf.in_tangent,
                    &mut kf.out_tangent,
                );
                true
            }
            "transform.position" => {
                let kfs = layer.transform.position.keyframes_mut();
                let kf = match kfs
                    .iter_mut()
                    .find(|k| (k.time_seconds() - at_s).abs() <= tol)
                {
                    Some(k) => k,
                    None => return false,
                };
                apply(
                    &mut kf.interpolation,
                    &mut kf.in_tangent,
                    &mut kf.out_tangent,
                );
                true
            }
            "transform.scale" => {
                let kfs = layer.transform.scale.keyframes_mut();
                let kf = match kfs
                    .iter_mut()
                    .find(|k| (k.time_seconds() - at_s).abs() <= tol)
                {
                    Some(k) => k,
                    None => return false,
                };
                apply(
                    &mut kf.interpolation,
                    &mut kf.in_tangent,
                    &mut kf.out_tangent,
                );
                true
            }
            _ => {
                let mut done = false;
                match with_graph_scalar(layer, path, |p| {
                    if let Some(kf) = p
                        .keyframes_mut()
                        .iter()
                        .position(|k| (k.time_seconds() - at_s).abs() <= tol)
                    {
                        let kf = &mut p.keyframes_mut()[kf];
                        apply(
                            &mut kf.interpolation,
                            &mut kf.in_tangent,
                            &mut kf.out_tangent,
                        );
                        done = true;
                    }
                }) {
                    Some(_) => done,

                    None => false,
                }
            }
        }
    }

    /// Value of the graph key at `at_s` for manual value entry (typed
    /// numbers in the graph bottom bar). Nearest key wins, tolerance-free.
    pub fn graph_key_current_value(&self, layer_id: &str, path: &str, at_s: f64) -> Option<f32> {
        self.graph_series(layer_id)
            .into_iter()
            .find(|se| se.path == path)
            .and_then(|se| {
                se.keys
                    .into_iter()
                    .map(|k| ((k.t - at_s).abs(), k.v))
                    .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
                    .map(|(_, v)| v)
            })
    }

    pub fn graph_series(&self, layer_id: &str) -> Vec<GraphSeries> {
        let comp = match self.active_composition() {
            Some(c) => c,
            None => return Vec::new(),
        };
        let layer = match comp.get_layer(layer_id) {
            Some(l) => l,
            None => return Vec::new(),
        };
        graph_candidates(layer)
            .into_iter()
            .enumerate()
            .filter_map(|(i, (path, label))| {
                let (keys, _) = graph_prop_read(layer, &path)?;
                if keys.is_empty() {
                    return None;
                }
                Some(GraphSeries {
                    path,
                    label,
                    color: GRAPH_COLORS[i % GRAPH_COLORS.len()],
                    keys,
                })
            })
            .collect()
    }

    /// Sample a graph path at absolute seconds (for curve drawing).
    pub fn evaluate_graph_param(&self, layer_id: &str, path: &str, seconds: f64) -> Option<f32> {
        let comp = self.active_composition()?;
        let layer = comp.get_layer(layer_id)?;
        let sec = seconds.max(0.0);
        let (base, comp_sfx) = split_graph_path(path)?;
        let is_vec2_base = matches!(
            base,
            "transform.anchor_point" | "transform.position" | "transform.scale"
        );
        if is_vec2_base != comp_sfx.is_some() {
            return None;
        }
        let axis = comp_sfx.unwrap_or(1);
        let get_vec = |p: &Property<Vec2>| {
            let v = if p.is_animated() {
                p.evaluate_at_seconds(sec)
            } else {
                p.value
            };
            if axis == 0 {
                v.x
            } else {
                v.y
            }
        };
        let get_f32 = |p: &Property<f32>| {
            if p.is_animated() {
                p.evaluate_at_seconds(sec)
            } else {
                p.value
            }
        };
        Some(match base {
            "transform.anchor_point" => get_vec(&layer.transform.anchor_point),
            "transform.position" => get_vec(&layer.transform.position),
            "transform.scale" => get_vec(&layer.transform.scale),
            "transform.rotation" => get_f32(&layer.transform.rotation),
            "transform.position_z" => get_f32(&layer.transform.position_z),
            "transform.anchor_z" => get_f32(&layer.transform.anchor_z),
            "transform.rotation_x" => get_f32(&layer.transform.rotation_x),
            "transform.rotation_y" => get_f32(&layer.transform.rotation_y),
            "opacity" => get_f32(&layer.opacity),
            "text.font_size" => match &layer.source {
                LayerSource::Text { font_size, .. } => get_f32(font_size),
                _ => return None,
            },
            "text.tracking" => match &layer.source {
                LayerSource::Text { tracking, .. } => get_f32(tracking),
                _ => return None,
            },
            "text.leading" => match &layer.source {
                LayerSource::Text { leading, .. } => get_f32(leading),
                _ => return None,
            },
            "text.stroke_width" => match &layer.source {
                LayerSource::Text { stroke_width, .. } => get_f32(stroke_width),
                _ => return None,
            },
            "text.baseline_shift" => match &layer.source {
                LayerSource::Text { baseline_shift, .. } => get_f32(baseline_shift),
                _ => return None,
            },
            "text.box_width" => match &layer.source {
                LayerSource::Text { box_width, .. } => get_f32(box_width),
                _ => return None,
            },
            "shape.rect_width" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Rectangle { width, .. },
                } => get_f32(width),
                _ => return None,
            },
            "shape.rect_height" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Rectangle { height, .. },
                } => get_f32(height),
                _ => return None,
            },
            "shape.corner_radius" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Rectangle { corner_radius, .. },
                } => get_f32(corner_radius),
                _ => return None,
            },
            "shape.ellipse_rx" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Ellipse { radius_x, .. },
                } => get_f32(radius_x),
                _ => return None,
            },
            "shape.ellipse_ry" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Ellipse { radius_y, .. },
                } => get_f32(radius_y),
                _ => return None,
            },
            _ => {
                let rest = base.strip_prefix("effect:")?;
                let mut parts = rest.splitn(2, ':');
                let (eid, pname) = (parts.next()?, parts.next()?);
                get_f32(layer.get_effect(eid)?.get_param_property(pname)?)
            }
        })
    }

    /// Move a keyframe to a new time/value, preserving interpolation.
    pub fn move_graph_keyframe(
        &mut self,
        layer_id: &str,
        path: &str,
        at_s: f64,
        new_t_s: f64,
        new_v: f32,
    ) -> bool {
        self.checkpoint();
        self.move_graph_keyframe_live(layer_id, path, at_s, new_t_s, new_v)
    }

    /// Move a keyframe without creating an undo checkpoint (for live drags;
    /// callers checkpoint once on drag start).
    pub fn move_graph_keyframe_live(
        &mut self,
        layer_id: &str,
        path: &str,
        at_s: f64,
        new_t_s: f64,
        new_v: f32,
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
        let (base, comp_sfx) = match split_graph_path(path) {
            Some(v) => v,
            None => return false,
        };
        let axis = comp_sfx.unwrap_or(0);
        let tol = 0.5 / fps.max(1.0);
        let new_tc = TimeCode::from_seconds(new_t_s.max(0.0), fps);
        match base {
            "transform.anchor_point" | "transform.position" | "transform.scale" => {
                let prop = match base {
                    "transform.anchor_point" => &mut layer.transform.anchor_point,
                    "transform.position" => &mut layer.transform.position,
                    _ => &mut layer.transform.scale,
                };
                let idx = match prop
                    .keyframes()
                    .iter()
                    .position(|k| (k.time_seconds() - at_s).abs() <= tol)
                {
                    Some(i) => i,
                    None => return false,
                };
                let mut kf = prop.keyframes()[idx].clone();
                let mut v = kf.value;
                if axis == 0 {
                    v.x = new_v;
                } else {
                    v.y = new_v;
                }
                kf.value = v;
                kf.time = new_tc;
                prop.keyframes_mut().remove(idx);
                prop.add_keyframe(kf);
                true
            }
            _ => {
                let mut done = false;
                match with_graph_scalar(layer, path, |p| {
                    let idx = match p
                        .keyframes()
                        .iter()
                        .position(|k| (k.time_seconds() - at_s).abs() <= tol)
                    {
                        Some(i) => i,
                        None => return,
                    };
                    let mut kf = p.keyframes()[idx].clone();
                    kf.value = new_v;
                    kf.time = new_tc;
                    p.keyframes_mut().remove(idx);
                    p.add_keyframe(kf);
                    done = true;
                }) {
                    Some(_) => done,

                    None => false,
                }
            }
        }
    }

    /// Toggle a keyframe at the current playback timecode for a property path on the layer.
    pub fn apply_animation_preset(&mut self, layer_id: &str, preset: AnimationPreset) {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let t0 = current_tc.seconds();

        let comp = match self.active_composition_mut() {
            Some(c) => c,
            None => return,
        };
        let fps = comp.frame_rate;
        let layer = match comp.get_layer_mut(layer_id) {
            Some(l) => l,
            None => return,
        };

        let tc = |s: f64| project::TimeCode::from_seconds(s, fps);
        let ez_f32 = |time_s: f64, val: f32, ease_out: (f32, f32), ease_in: (f32, f32)| {
            let mut kf = project::Keyframe::new(tc(time_s), val);
            kf.interpolation = project::KeyframeInterpolation::Bezier;
            kf.out_tangent = Some(project::KeyframeTangent::new(ease_out.0, ease_out.1));
            kf.in_tangent = Some(project::KeyframeTangent::new(ease_in.0, ease_in.1));
            kf
        };
        let ez_vec2 =
            |time_s: f64, val: project::Vec2, ease_out: (f32, f32), ease_in: (f32, f32)| {
                let mut kf = project::Keyframe::new(tc(time_s), val);
                kf.interpolation = project::KeyframeInterpolation::Bezier;
                kf.out_tangent = Some(project::KeyframeTangent::new(ease_out.0, ease_out.1));
                kf.in_tangent = Some(project::KeyframeTangent::new(ease_in.0, ease_in.1));
                kf
            };
        let lin_f32 = |time_s: f64, val: f32| {
            let mut kf = project::Keyframe::new(tc(time_s), val);
            kf.interpolation = project::KeyframeInterpolation::Linear;
            kf.out_tangent = Some(project::KeyframeTangent::new(1.0 / 3.0, 1.0 / 3.0));
            kf.in_tangent = Some(project::KeyframeTangent::new(2.0 / 3.0, 2.0 / 3.0));
            kf
        };
        let lin_vec2 = |time_s: f64, val: project::Vec2| {
            let mut kf = project::Keyframe::new(tc(time_s), val);
            kf.interpolation = project::KeyframeInterpolation::Linear;
            kf.out_tangent = Some(project::KeyframeTangent::new(1.0 / 3.0, 1.0 / 3.0));
            kf.in_tangent = Some(project::KeyframeTangent::new(2.0 / 3.0, 2.0 / 3.0));
            kf
        };
        let hold_f32 = |time_s: f64, val: f32| {
            let mut kf = project::Keyframe::new(tc(time_s), val);
            kf.interpolation = project::KeyframeInterpolation::Hold;
            kf
        };

        let current_pos = if layer.transform.position.is_animated() {
            layer.transform.position.evaluate_at(&current_tc)
        } else {
            layer.transform.position.value
        };
        let current_scale = if layer.transform.scale.is_animated() {
            layer.transform.scale.evaluate_at(&current_tc)
        } else {
            layer.transform.scale.value
        };
        let current_rot = if layer.transform.rotation.is_animated() {
            layer.transform.rotation.evaluate_at(&current_tc)
        } else {
            layer.transform.rotation.value
        };

        let back_out = ((0.175, 0.885), (0.32, 1.275));
        let back_in = ((0.6, -0.28), (0.735, 0.045));
        let expo_out = ((0.19, 1.0), (0.22, 1.0));
        let expo_in = ((0.95, 0.05), (0.795, 0.035));
        let ease_out = ((0.25, 0.46), (0.45, 0.94)); // QuadOut
        let ease_in = ((0.55, 0.085), (0.68, 0.53)); // QuadIn
        let easy_ease = ((0.42, 0.0), (0.58, 1.0));
        let sine_in_out = ((0.445, 0.05), (0.55, 0.95));

        match preset {
            AnimationPreset::FadeIn => {
                layer
                    .opacity
                    .add_keyframe(ez_f32(t0, 0.0, easy_ease.0, easy_ease.1));
                layer
                    .opacity
                    .add_keyframe(ez_f32(t0 + 0.5, 100.0, easy_ease.0, easy_ease.1));
            }
            AnimationPreset::FadeOut => {
                layer
                    .opacity
                    .add_keyframe(ez_f32(t0, 100.0, ease_in.0, ease_in.1));
                layer
                    .opacity
                    .add_keyframe(ez_f32(t0 + 0.5, 0.0, ease_in.0, ease_in.1));
            }
            AnimationPreset::SlideInUp => {
                layer.transform.position.add_keyframe(ez_vec2(
                    t0,
                    project::Vec2 {
                        x: current_pos.x,
                        y: current_pos.y + 200.0,
                    },
                    ease_out.0,
                    ease_out.1,
                ));
                layer.transform.position.add_keyframe(ez_vec2(
                    t0 + 0.5,
                    current_pos,
                    ease_out.0,
                    ease_out.1,
                ));
            }
            AnimationPreset::SlideInDown => {
                layer.transform.position.add_keyframe(ez_vec2(
                    t0,
                    project::Vec2 {
                        x: current_pos.x,
                        y: current_pos.y - 200.0,
                    },
                    ease_out.0,
                    ease_out.1,
                ));
                layer.transform.position.add_keyframe(ez_vec2(
                    t0 + 0.5,
                    current_pos,
                    ease_out.0,
                    ease_out.1,
                ));
            }
            AnimationPreset::SlideInLeft => {
                layer.transform.position.add_keyframe(ez_vec2(
                    t0,
                    project::Vec2 {
                        x: current_pos.x + 200.0,
                        y: current_pos.y,
                    },
                    ease_out.0,
                    ease_out.1,
                ));
                layer.transform.position.add_keyframe(ez_vec2(
                    t0 + 0.5,
                    current_pos,
                    ease_out.0,
                    ease_out.1,
                ));
            }
            AnimationPreset::SlideInRight => {
                layer.transform.position.add_keyframe(ez_vec2(
                    t0,
                    project::Vec2 {
                        x: current_pos.x - 200.0,
                        y: current_pos.y,
                    },
                    ease_out.0,
                    ease_out.1,
                ));
                layer.transform.position.add_keyframe(ez_vec2(
                    t0 + 0.5,
                    current_pos,
                    ease_out.0,
                    ease_out.1,
                ));
            }
            AnimationPreset::PopIn => {
                layer.transform.scale.add_keyframe(ez_vec2(
                    t0,
                    project::Vec2 { x: 0.0, y: 0.0 },
                    back_out.0,
                    back_out.1,
                ));
                layer.transform.scale.add_keyframe(ez_vec2(
                    t0 + 0.4,
                    project::Vec2 { x: 100.0, y: 100.0 },
                    back_out.0,
                    back_out.1,
                ));
            }
            AnimationPreset::DropIn => {
                layer.transform.position.add_keyframe(ez_vec2(
                    t0,
                    project::Vec2 {
                        x: current_pos.x,
                        y: current_pos.y - 300.0,
                    },
                    back_out.0,
                    back_out.1,
                ));
                layer.transform.position.add_keyframe(ez_vec2(
                    t0 + 0.6,
                    current_pos,
                    back_out.0,
                    back_out.1,
                ));
            }
            AnimationPreset::WhipIn => {
                layer.transform.position.add_keyframe(ez_vec2(
                    t0,
                    project::Vec2 {
                        x: current_pos.x + 400.0,
                        y: current_pos.y,
                    },
                    expo_out.0,
                    expo_out.1,
                ));
                layer.transform.position.add_keyframe(ez_vec2(
                    t0 + 0.35,
                    current_pos,
                    expo_out.0,
                    expo_out.1,
                ));
            }
            AnimationPreset::SlideOutUp => {
                layer.transform.position.add_keyframe(ez_vec2(
                    t0,
                    current_pos,
                    expo_in.0,
                    expo_in.1,
                ));
                layer.transform.position.add_keyframe(ez_vec2(
                    t0 + 0.5,
                    project::Vec2 {
                        x: current_pos.x,
                        y: current_pos.y - 200.0,
                    },
                    expo_in.0,
                    expo_in.1,
                ));
            }
            AnimationPreset::SlideOutDown => {
                layer.transform.position.add_keyframe(ez_vec2(
                    t0,
                    current_pos,
                    expo_in.0,
                    expo_in.1,
                ));
                layer.transform.position.add_keyframe(ez_vec2(
                    t0 + 0.5,
                    project::Vec2 {
                        x: current_pos.x,
                        y: current_pos.y + 200.0,
                    },
                    expo_in.0,
                    expo_in.1,
                ));
            }
            AnimationPreset::SlideOutLeft => {
                layer.transform.position.add_keyframe(ez_vec2(
                    t0,
                    current_pos,
                    expo_in.0,
                    expo_in.1,
                ));
                layer.transform.position.add_keyframe(ez_vec2(
                    t0 + 0.5,
                    project::Vec2 {
                        x: current_pos.x - 200.0,
                        y: current_pos.y,
                    },
                    expo_in.0,
                    expo_in.1,
                ));
            }
            AnimationPreset::SlideOutRight => {
                layer.transform.position.add_keyframe(ez_vec2(
                    t0,
                    current_pos,
                    expo_in.0,
                    expo_in.1,
                ));
                layer.transform.position.add_keyframe(ez_vec2(
                    t0 + 0.5,
                    project::Vec2 {
                        x: current_pos.x + 200.0,
                        y: current_pos.y,
                    },
                    expo_in.0,
                    expo_in.1,
                ));
            }
            AnimationPreset::ShrinkOut => {
                layer.transform.scale.add_keyframe(ez_vec2(
                    t0,
                    current_scale,
                    back_in.0,
                    back_in.1,
                ));
                layer.transform.scale.add_keyframe(ez_vec2(
                    t0 + 0.4,
                    project::Vec2 { x: 0.0, y: 0.0 },
                    back_in.0,
                    back_in.1,
                ));
            }
            AnimationPreset::DropOut => {
                layer.transform.position.add_keyframe(ez_vec2(
                    t0,
                    current_pos,
                    expo_in.0,
                    expo_in.1,
                ));
                layer.transform.position.add_keyframe(ez_vec2(
                    t0 + 0.5,
                    project::Vec2 {
                        x: current_pos.x,
                        y: current_pos.y + 300.0,
                    },
                    expo_in.0,
                    expo_in.1,
                ));
            }
            AnimationPreset::Pulse => {
                layer.transform.scale.add_keyframe(ez_vec2(
                    t0,
                    current_scale,
                    sine_in_out.0,
                    sine_in_out.1,
                ));
                layer.transform.scale.add_keyframe(ez_vec2(
                    t0 + 0.25,
                    project::Vec2 {
                        x: current_scale.x * 1.1,
                        y: current_scale.y * 1.1,
                    },
                    sine_in_out.0,
                    sine_in_out.1,
                ));
                layer.transform.scale.add_keyframe(ez_vec2(
                    t0 + 0.5,
                    current_scale,
                    sine_in_out.0,
                    sine_in_out.1,
                ));
            }
            AnimationPreset::Shake => {
                let steps = [0.0, -20.0, 20.0, -15.0, 15.0, -8.0, 8.0, 0.0];
                let dt = 0.5 / 7.0;
                for (i, &offset) in steps.iter().enumerate() {
                    layer.transform.position.add_keyframe(lin_vec2(
                        t0 + (i as f64) * dt,
                        project::Vec2 {
                            x: current_pos.x + offset,
                            y: current_pos.y,
                        },
                    ));
                }
            }
            AnimationPreset::Float => {
                layer.transform.position.add_keyframe(ez_vec2(
                    t0,
                    current_pos,
                    sine_in_out.0,
                    sine_in_out.1,
                ));
                layer.transform.position.add_keyframe(ez_vec2(
                    t0 + 0.5,
                    project::Vec2 {
                        x: current_pos.x,
                        y: current_pos.y - 15.0,
                    },
                    sine_in_out.0,
                    sine_in_out.1,
                ));
                layer.transform.position.add_keyframe(ez_vec2(
                    t0 + 1.0,
                    current_pos,
                    sine_in_out.0,
                    sine_in_out.1,
                ));
            }
            AnimationPreset::Spin => {
                layer
                    .transform
                    .rotation
                    .add_keyframe(lin_f32(t0, current_rot));
                layer
                    .transform
                    .rotation
                    .add_keyframe(lin_f32(t0 + 0.5, current_rot + 360.0));
            }
            AnimationPreset::Flash => {
                let dt = 0.4 / 4.0;
                for i in 0..5 {
                    let val = if i % 2 == 0 { 100.0 } else { 0.0 };
                    layer
                        .opacity
                        .add_keyframe(hold_f32(t0 + (i as f64) * dt, val));
                }
            }
        }
    }
}
