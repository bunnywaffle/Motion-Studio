// Split from state.rs (Phase 3): EditorState impl part.
use super::*;

impl EditorState {
    /// Save every animated transform/opacity track on `layer` as a named
    /// user preset, then persist the preset list to disk. Re-saving under an
    /// existing name overwrites it. Returns the number of captured tracks.
    pub fn save_layer_animation_as_preset(
        &mut self,
        layer_id: &str,
        name: impl Into<String>,
    ) -> Result<usize, String> {
        let name = name.into().trim().to_string();
        let name = if name.is_empty() {
            "Untitled Animation".to_string()
        } else {
            name
        };
        let comp = self
            .active_composition()
            .ok_or_else(|| "no active composition".to_string())?;
        let layer = comp
            .get_layer(layer_id)
            .ok_or_else(|| "layer not found".to_string())?;
        let preset = UserAnimationPreset::capture(layer, name.clone());
        if preset.tracks.is_empty() {
            return Err("Layer has no animated properties to save".to_string());
        }
        let count = preset.tracks.len();
        match self
            .user_animation_presets
            .iter()
            .position(|p| p.name == name)
        {
            Some(i) => self.user_animation_presets[i] = preset,
            None => self.user_animation_presets.push(preset),
        }
        save_user_animation_presets(&self.user_animation_presets)?;
        Ok(count)
    }

    /// Apply a stored user preset to `layer_id`, replacing those properties'
    /// keyframes. Returns true when at least one track matched.
    pub fn apply_user_preset(&mut self, layer_id: &str, index: usize) -> bool {
        let Some(preset) = self.user_animation_presets.get(index).cloned() else {
            return false;
        };
        self.checkpoint();
        let Some(comp) = self.active_composition_mut() else {
            return false;
        };
        let Some(layer) = comp.get_layer_mut(layer_id) else {
            return false;
        };
        let mut applied = false;
        for track in &preset.tracks {
            match track {
                PresetTrack::Vec2 { path, keyframes } => {
                    let prop = match path.as_str() {
                        "transform.anchor_point" => Some(&mut layer.transform.anchor_point),
                        "transform.position" => Some(&mut layer.transform.position),
                        "transform.scale" => Some(&mut layer.transform.scale),
                        _ => None,
                    };
                    if let Some(p) = prop {
                        p.keyframes = keyframes.clone();
                        p.animated = !keyframes.is_empty();
                        applied = true;
                    }
                }
                PresetTrack::F32 { path, keyframes } => {
                    let prop = match path.as_str() {
                        "transform.rotation" => Some(&mut layer.transform.rotation),
                        "transform.position_z" => Some(&mut layer.transform.position_z),
                        "transform.anchor_z" => Some(&mut layer.transform.anchor_z),
                        "transform.rotation_x" => Some(&mut layer.transform.rotation_x),
                        "transform.rotation_y" => Some(&mut layer.transform.rotation_y),
                        "opacity" => Some(&mut layer.opacity),
                        _ => None,
                    };
                    if let Some(p) = prop {
                        p.keyframes = keyframes.clone();
                        p.animated = !keyframes.is_empty();
                        applied = true;
                    }
                }
            }
        }
        applied
    }

    /// Remove a stored user preset and persist the trimmed list.
    pub fn delete_user_preset(&mut self, index: usize) {
        if index < self.user_animation_presets.len() {
            self.user_animation_presets.remove(index);
            let _ = save_user_animation_presets(&self.user_animation_presets);
        }
    }

    pub fn toggle_layer_keyframe_at_current_time(&mut self, layer_id: &str, prop_path: &str) {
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
                let val = if layer.transform.anchor_point.is_animated() {
                    layer.transform.anchor_point.evaluate_at(&current_tc)
                } else {
                    layer.transform.anchor_point.value
                };
                layer
                    .transform
                    .anchor_point
                    .toggle_keyframe(current_tc, val);
            }
            "transform.position" => {
                let val = if layer.transform.position.is_animated() {
                    layer.transform.position.evaluate_at(&current_tc)
                } else {
                    layer.transform.position.value
                };
                layer.transform.position.toggle_keyframe(current_tc, val);
            }
            "transform.scale" => {
                let val = if layer.transform.scale.is_animated() {
                    layer.transform.scale.evaluate_at(&current_tc)
                } else {
                    layer.transform.scale.value
                };
                layer.transform.scale.toggle_keyframe(current_tc, val);
            }
            "transform.rotation" => {
                let val = if layer.transform.rotation.is_animated() {
                    layer.transform.rotation.evaluate_at(&current_tc)
                } else {
                    layer.transform.rotation.value
                };
                layer.transform.rotation.toggle_keyframe(current_tc, val);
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
                let val = if prop.is_animated() {
                    prop.evaluate_at(&current_tc)
                } else {
                    prop.value
                };
                prop.toggle_keyframe(current_tc, val);
            }
            "opacity" => {
                let val = if layer.opacity.is_animated() {
                    layer.opacity.evaluate_at(&current_tc)
                } else {
                    layer.opacity.value
                };
                layer.opacity.toggle_keyframe(current_tc, val);
            }
            "text.font_size" => {
                if let LayerSource::Text {
                    ref mut font_size, ..
                } = layer.source
                {
                    let val = if font_size.is_animated() {
                        font_size.evaluate_at(&current_tc)
                    } else {
                        font_size.value
                    };
                    font_size.toggle_keyframe(current_tc, val);
                }
            }
            "text.tracking" => {
                if let LayerSource::Text {
                    ref mut tracking, ..
                } = layer.source
                {
                    let val = if tracking.is_animated() {
                        tracking.evaluate_at(&current_tc)
                    } else {
                        tracking.value
                    };
                    tracking.toggle_keyframe(current_tc, val);
                }
            }
            "text.leading" => {
                if let LayerSource::Text {
                    ref mut leading, ..
                } = layer.source
                {
                    let val = if leading.is_animated() {
                        leading.evaluate_at(&current_tc)
                    } else {
                        leading.value
                    };
                    leading.toggle_keyframe(current_tc, val);
                }
            }
            "text.stroke_width" => {
                if let LayerSource::Text {
                    ref mut stroke_width,
                    ..
                } = layer.source
                {
                    let val = if stroke_width.is_animated() {
                        stroke_width.evaluate_at(&current_tc)
                    } else {
                        stroke_width.value
                    };
                    stroke_width.toggle_keyframe(current_tc, val);
                }
            }
            "text.baseline_shift" => {
                if let LayerSource::Text {
                    ref mut baseline_shift,
                    ..
                } = layer.source
                {
                    let val = if baseline_shift.is_animated() {
                        baseline_shift.evaluate_at(&current_tc)
                    } else {
                        baseline_shift.value
                    };
                    baseline_shift.toggle_keyframe(current_tc, val);
                }
            }
            "text.box_width" => {
                if let LayerSource::Text {
                    ref mut box_width, ..
                } = layer.source
                {
                    let val = if box_width.is_animated() {
                        box_width.evaluate_at(&current_tc)
                    } else {
                        box_width.value
                    };
                    box_width.toggle_keyframe(current_tc, val);
                }
            }
            "text.fill_color" => {
                if let LayerSource::Text {
                    ref mut fill_color, ..
                } = layer.source
                {
                    let val = if fill_color.is_animated() {
                        fill_color.evaluate_at(&current_tc)
                    } else {
                        fill_color.value
                    };
                    fill_color.toggle_keyframe(current_tc, val);
                }
            }
            "text.stroke_color" => {
                if let LayerSource::Text {
                    ref mut stroke_color,
                    ..
                } = layer.source
                {
                    let val = if stroke_color.is_animated() {
                        stroke_color.evaluate_at(&current_tc)
                    } else {
                        stroke_color.value
                    };
                    stroke_color.toggle_keyframe(current_tc, val);
                }
            }
            "solid.color" => {
                if let LayerSource::Solid { ref mut color, .. } = layer.source {
                    let val = if color.is_animated() {
                        color.evaluate_at(&current_tc)
                    } else {
                        color.value
                    };
                    color.toggle_keyframe(current_tc, val);
                }
            }
            "shape.fill" => {
                if let LayerSource::Shape { ref mut shape_type } = layer.source {
                    let fill = match shape_type {
                        ShapeType::Rectangle { ref mut fill, .. }
                        | ShapeType::Ellipse { ref mut fill, .. }
                        | ShapeType::Path { ref mut fill, .. } => fill,
                    };
                    let val = if fill.is_animated() {
                        fill.evaluate_at(&current_tc)
                    } else {
                        fill.value
                    };
                    fill.toggle_keyframe(current_tc, val);
                }
            }
            "solid.gradient" => {
                if let LayerSource::Solid {
                    ref mut fill_gradient,
                    ..
                } = layer.source
                {
                    Self::toggle_gradient_keyframe(fill_gradient, current_tc);
                }
            }
            "shape.gradient" => {
                if let LayerSource::Shape { ref mut shape_type } = layer.source {
                    let slot = match shape_type {
                        ShapeType::Rectangle {
                            ref mut fill_gradient,
                            ..
                        }
                        | ShapeType::Ellipse {
                            ref mut fill_gradient,
                            ..
                        }
                        | ShapeType::Path {
                            ref mut fill_gradient,
                            ..
                        } => fill_gradient,
                    };
                    Self::toggle_gradient_keyframe(slot, current_tc);
                }
            }
            "text.fill_gradient" => {
                if let LayerSource::Text {
                    ref mut fill_gradient,
                    ..
                } = layer.source
                {
                    Self::toggle_gradient_keyframe(fill_gradient, current_tc);
                }
            }
            "text.stroke_gradient" => {
                if let LayerSource::Text {
                    ref mut stroke_gradient,
                    ..
                } = layer.source
                {
                    Self::toggle_gradient_keyframe(stroke_gradient, current_tc);
                }
            }
            "shape.rect_width" => {
                if let LayerSource::Shape {
                    shape_type: project::ShapeType::Rectangle { ref mut width, .. },
                } = layer.source
                {
                    let val = if width.is_animated() {
                        width.evaluate_at(&current_tc)
                    } else {
                        width.value
                    };
                    width.toggle_keyframe(current_tc, val);
                }
            }
            "shape.rect_height" => {
                if let LayerSource::Shape {
                    shape_type: project::ShapeType::Rectangle { ref mut height, .. },
                } = layer.source
                {
                    let val = if height.is_animated() {
                        height.evaluate_at(&current_tc)
                    } else {
                        height.value
                    };
                    height.toggle_keyframe(current_tc, val);
                }
            }
            "shape.corner_radius" => {
                if let LayerSource::Shape {
                    shape_type:
                        project::ShapeType::Rectangle {
                            ref mut corner_radius,
                            ..
                        },
                } = layer.source
                {
                    let val = if corner_radius.is_animated() {
                        corner_radius.evaluate_at(&current_tc)
                    } else {
                        corner_radius.value
                    };
                    corner_radius.toggle_keyframe(current_tc, val);
                }
            }
            "shape.ellipse_rx" => {
                if let LayerSource::Shape {
                    shape_type:
                        project::ShapeType::Ellipse {
                            ref mut radius_x, ..
                        },
                } = layer.source
                {
                    let val = if radius_x.is_animated() {
                        radius_x.evaluate_at(&current_tc)
                    } else {
                        radius_x.value
                    };
                    radius_x.toggle_keyframe(current_tc, val);
                }
            }
            "shape.ellipse_ry" => {
                if let LayerSource::Shape {
                    shape_type:
                        project::ShapeType::Ellipse {
                            ref mut radius_y, ..
                        },
                } = layer.source
                {
                    let val = if radius_y.is_animated() {
                        radius_y.evaluate_at(&current_tc)
                    } else {
                        radius_y.value
                    };
                    radius_y.toggle_keyframe(current_tc, val);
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
                                let val = if prop.is_animated() {
                                    prop.evaluate_at(&current_tc)
                                } else {
                                    prop.value
                                };
                                prop.toggle_keyframe(current_tc, val);
                            } else if let Some(prop) = fx.get_color_property_mut(param_name) {
                                let val = if prop.is_animated() {
                                    prop.evaluate_at(&current_tc)
                                } else {
                                    prop.value
                                };
                                prop.toggle_keyframe(current_tc, val);
                            } else if let Some(prop) = fx.get_bool_property_mut(param_name) {
                                let val = if prop.is_animated() {
                                    prop.evaluate_at(&current_tc)
                                } else {
                                    prop.value
                                };
                                prop.toggle_keyframe(current_tc, val);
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
                                let val = if mask.path.is_animated() {
                                    mask.path.evaluate_at(&current_tc)
                                } else {
                                    mask.path.value.clone()
                                };
                                mask.path.toggle_keyframe(current_tc, val);
                            }
                        } else if let Some(mask) = layer.get_mask_mut(mask_id) {
                            if let Some(prop) = mask.get_param_property_mut(param_name) {
                                let val = if prop.is_animated() {
                                    prop.evaluate_at(&current_tc)
                                } else {
                                    prop.value
                                };
                                prop.toggle_keyframe(current_tc, val);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Seek the playback clock to `time_seconds`.
    pub fn seek(&mut self, time_seconds: f64) {
        self.clock.seek_seconds(time_seconds);
    }

    /// Toggle a keyframe at the current playhead time for a property path on the layer.
    pub fn toggle_layer_property_keyframe_at_playhead(&mut self, layer_id: &str, prop_path: &str) {
        self.toggle_layer_keyframe_at_current_time(layer_id, prop_path);
    }

    /// Retrieve the modifier graph attached to a property path on a layer.
    /// Any scrub-keyed alias folds through the canonical funnel first, so
    /// storage (always canonical) is found in one lookup.
    pub fn get_layer_modifier_graph(
        &self,
        layer_id: &str,
        prop_path: &str,
    ) -> Option<project::ModifierGraph> {
        // Node-graph effects carry their graph inline on the effect itself
        // (`graph:{fx_id}`), not in the layer's modifier-graph map.
        if let Some(fx_id) = prop_path.strip_prefix("graph:") {
            let comp = self.active_composition()?;
            let layer = comp.get_layer(layer_id)?;
            let effect = layer.effects.iter().find(|e| e.id == fx_id)?;
            return effect.node_graph_data().cloned();
        }
        let comp = self.active_composition()?;
        let layer = comp.get_layer(layer_id)?;
        layer
            .get_modifier_graph(&Self::canonical_modifier_path(prop_path))
            .cloned()
    }

    /// Canonical modifier-graph / property-link path. The evaluator,
    /// stopwatches and base-value readers only speak the canonical
    /// dialects (`transform.*`, `opacity`, `shape.*`, `text.*`,
    /// `mask:{mask}:{param}`, `effect:{id}:{param}`), so scrub-keyed
    /// bindings (`rect_w`, `text_tracking:50`,
    /// `mask:{layer}:{mask}:{param}:{mult}`, `fx:{id}:{field}`, ???)
    /// fold to them here — one funnel for every reader and writer.
    pub(crate) fn canonical_modifier_path(path: &str) -> String {
        match path {
            "rect_w" => return "shape.rect_width".to_string(),
            "rect_h" => return "shape.rect_height".to_string(),
            "rect_cr" => return "shape.corner_radius".to_string(),
            "ellipse_rx" | "ellipse_sw" => return "shape.ellipse_rx".to_string(),
            "ellipse_ry" | "ellipse_sh" => return "shape.ellipse_ry".to_string(),
            "anchor_x" => return "transform.anchor_point.x".to_string(),
            "anchor_y" => return "transform.anchor_point.y".to_string(),
            "pos_x" => return "transform.position.x".to_string(),
            "pos_y" => return "transform.position.y".to_string(),
            "scale_u" | "scale_x" => return "transform.scale.x".to_string(),
            "scale_y" => return "transform.scale.y".to_string(),
            "rotation" => return "transform.rotation".to_string(),
            "pos_z" => return "transform.position_z".to_string(),
            "anchor_z" => return "transform.anchor_z".to_string(),
            "rot_x" => return "transform.rotation_x".to_string(),
            "rot_y" => return "transform.rotation_y".to_string(),
            "font_size" => return "text.font_size".to_string(),
            _ => {}
        }
        // Text scrub keys (`text_tracking`, `text_leading`, `text_stroke_w`,
        // `text_baseline`, `text_box_w/h`, each with an optional `:<mult>`)
        // fold to the dotted dialect the evaluator speaks; already-dotted
        // paths pass through.
        if path.starts_with("text.") {
            return path.to_string();
        }
        let head = path.split(':').next().unwrap_or(path);
        match head {
            "text_tracking" => return "text.tracking".to_string(),
            "text_leading" => return "text.leading".to_string(),
            "text_stroke_w" => return "text.stroke_width".to_string(),
            "text_baseline" => return "text.baseline_shift".to_string(),
            "text_box_w" => return "text.box_width".to_string(),
            "text_box_h" => return "text.box_height".to_string(),
            _ => {}
        }
        // Mask keys: `mask:{mask}:{param}` already canonical; the legacy
        // inspector form carries the layer id and scrub mult
        // (`mask:{layer}:{mask}:{param}[:{mult}]`) — drop both.
        if let Some(rest) = path.strip_prefix("mask:") {
            let parts: Vec<&str> = rest.split(':').collect();
            if parts.len() >= 3 {
                return format!("mask:{}:{}", parts[1], parts[2]);
            }
            return path.to_string();
        }
        // Effect scrub keys fold to the canonical `effect:` dialect.
        if let Some(rest) = path.strip_prefix("fx:") {
            let parts: Vec<&str> = rest.splitn(2, ':').collect();
            if parts.len() == 2 {
                return format!("effect:{}:{}", parts[0], parts[1]);
            }
        }
        path.to_string()
    }

    /// Set or update the modifier graph for a property path on a layer.
    pub fn set_layer_modifier_graph(
        &mut self,
        layer_id: &str,
        prop_path: &str,
        graph: project::ModifierGraph,
    ) {
        // Node-graph effects store the graph inline (see get_layer_modifier_graph).
        if let Some(fx_id) = prop_path.strip_prefix("graph:") {
            let fx: &str = fx_id;
            if let Some(comp) = self.active_composition_mut() {
                if let Some(layer) = comp.get_layer_mut(layer_id) {
                    if let Some(effect) = layer.effects.iter_mut().find(|e| e.id == fx) {
                        effect.set_node_graph(graph);
                    }
                }
            }
            return;
        }
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                layer.set_modifier_graph(Self::canonical_modifier_path(prop_path), graph);
            }
        }
    }

    /// Ensure a modifier graph exists for a property (creating default passthrough if missing) and return it.
    pub fn ensure_layer_modifier_graph(
        &mut self,
        layer_id: &str,
        prop_path: &str,
    ) -> project::ModifierGraph {
        if let Some(existing) = self.get_layer_modifier_graph(layer_id, prop_path) {
            existing
        } else {
            let default_graph = project::ModifierGraph::default_passthrough();
            self.set_layer_modifier_graph(layer_id, prop_path, default_graph.clone());
            default_graph
        }
    }

    /// Remove the modifier graph for a property path on a layer.
    pub fn remove_layer_modifier_graph(&mut self, layer_id: &str, prop_path: &str) {
        if self.get_layer_modifier_graph(layer_id, prop_path).is_none() {
            return;
        }
        self.checkpoint();
        if let Some(fx_id) = prop_path.strip_prefix("graph:") {
            if let Some(comp) = self.active_composition_mut() {
                if let Some(layer) = comp.get_layer_mut(layer_id) {
                    if let Some(effect) = layer.effects.iter_mut().find(|e| e.id == fx_id) {
                        if let project::EffectType::NodeGraph { graph } = &mut effect.effect_type {
                            *graph = None;
                        }
                    }
                }
            }
            return;
        }
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                layer.remove_modifier_graph(&Self::canonical_modifier_path(prop_path));
            }
        }
    }

    /// Read the current un-modified base value for a property path on a layer.
    pub fn get_layer_property_base_value(&self, layer_id: &str, prop_path: &str) -> f32 {
        let tc = self.clock.timecode();
        let comp = match self.active_composition() {
            Some(c) => c,
            None => return 0.0,
        };
        let layer = match comp.get_layer(layer_id) {
            Some(l) => l,
            None => return 0.0,
        };
        match prop_path {
            "transform.anchor_point.x" | "anchor_x" => {
                layer.transform.anchor_point.evaluate_at(&tc).x
            }
            "transform.anchor_point.y" | "anchor_y" => {
                layer.transform.anchor_point.evaluate_at(&tc).y
            }
            "transform.position.x" | "pos_x" => layer.transform.position.evaluate_at(&tc).x,
            "transform.position.y" | "pos_y" => layer.transform.position.evaluate_at(&tc).y,
            "transform.scale.x" | "scale_x" => layer.transform.scale.evaluate_at(&tc).x,
            "transform.scale.y" | "scale_y" => layer.transform.scale.evaluate_at(&tc).y,
            "transform.rotation" | "rotation" => layer.transform.rotation.evaluate_at(&tc),
            "transform.position_z" | "pos_z" => layer.transform.position_z.evaluate_at(&tc),
            "transform.anchor_z" | "anchor_z" => layer.transform.anchor_z.evaluate_at(&tc),
            "transform.rotation_x" | "rot_x" => layer.transform.rotation_x.evaluate_at(&tc),
            "transform.rotation_y" | "rot_y" => layer.transform.rotation_y.evaluate_at(&tc),
            "opacity" => layer.opacity.evaluate_at(&tc),
            "shape.rect_width" | "rect_w" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Rectangle { width, .. },
                } => width.evaluate_at(&tc),
                _ => 0.0,
            },
            "shape.rect_height" | "rect_h" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Rectangle { height, .. },
                } => height.evaluate_at(&tc),
                _ => 0.0,
            },
            "shape.corner_radius" | "rect_cr" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Rectangle { corner_radius, .. },
                } => corner_radius.evaluate_at(&tc),
                _ => 0.0,
            },
            "shape.ellipse_rx" | "ellipse_rx" | "ellipse_sw" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Ellipse { radius_x, .. },
                } => {
                    if prop_path == "ellipse_sw" {
                        radius_x.evaluate_at(&tc) * 2.0
                    } else {
                        radius_x.evaluate_at(&tc)
                    }
                }
                _ => 0.0,
            },
            "shape.ellipse_ry" | "ellipse_ry" | "ellipse_sh" => match &layer.source {
                LayerSource::Shape {
                    shape_type: ShapeType::Ellipse { radius_y, .. },
                } => {
                    if prop_path == "ellipse_sh" {
                        radius_y.evaluate_at(&tc) * 2.0
                    } else {
                        radius_y.evaluate_at(&tc)
                    }
                }
                _ => 0.0,
            },
            "shape.stroke_width" => match &layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Rectangle { stroke_width, .. }
                        | ShapeType::Ellipse { stroke_width, .. }
                        | ShapeType::Path { stroke_width, .. },
                } => stroke_width.evaluate_at(&tc),
                _ => 0.0,
            },
            "shape.dash" => match &layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Rectangle { dash, .. }
                        | ShapeType::Ellipse { dash, .. }
                        | ShapeType::Path { dash, .. },
                } => dash.evaluate_at(&tc),
                _ => 0.0,
            },
            "shape.dash_gap" => match &layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Rectangle { dash_gap, .. }
                        | ShapeType::Ellipse { dash_gap, .. }
                        | ShapeType::Path { dash_gap, .. },
                } => dash_gap.evaluate_at(&tc),
                _ => 0.0,
            },
            "shape.dash_offset" => match &layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Rectangle { dash_offset, .. }
                        | ShapeType::Ellipse { dash_offset, .. }
                        | ShapeType::Path { dash_offset, .. },
                } => dash_offset.evaluate_at(&tc),
                _ => 0.0,
            },
            "text.font_size" => match &layer.source {
                LayerSource::Text { font_size, .. } => font_size.evaluate_at(&tc),
                _ => 0.0,
            },
            "text.tracking" => match &layer.source {
                LayerSource::Text { tracking, .. } => tracking.evaluate_at(&tc),
                _ => 0.0,
            },
            "text.leading" => match &layer.source {
                LayerSource::Text { leading, .. } => leading.evaluate_at(&tc),
                _ => 0.0,
            },
            "text.stroke_width" => match &layer.source {
                LayerSource::Text { stroke_width, .. } => stroke_width.evaluate_at(&tc),
                _ => 0.0,
            },
            "text.baseline_shift" => match &layer.source {
                LayerSource::Text { baseline_shift, .. } => baseline_shift.evaluate_at(&tc),
                _ => 0.0,
            },
            "text.box_width" => match &layer.source {
                LayerSource::Text { box_width, .. } => box_width.evaluate_at(&tc),
                _ => 0.0,
            },
            "text.box_height" => match &layer.source {
                LayerSource::Text { box_height, .. } => box_height.evaluate_at(&tc),
                _ => 0.0,
            },
            // Color paths surface the RED channel (0..1) as the scalar view;
            // a bound modifier graph fans its output over R/G/B/A.
            "solid.color" => match &layer.source {
                LayerSource::Solid { color, .. } => color.evaluate_at(&tc).r,
                _ => 0.0,
            },
            "text.fill_color" => match &layer.source {
                LayerSource::Text { fill_color, .. } => fill_color.evaluate_at(&tc).r,
                _ => 0.0,
            },
            "text.stroke_color" => match &layer.source {
                LayerSource::Text { stroke_color, .. } => stroke_color.evaluate_at(&tc).r,
                _ => 0.0,
            },
            "shape.fill" => match &layer.source {
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Rectangle { fill, .. }
                        | ShapeType::Ellipse { fill, .. }
                        | ShapeType::Path { fill, .. },
                } => fill.evaluate_at(&tc).r,
                _ => 0.0,
            },
            _ => {
                // Mask scalars share the canonical `mask:{mask}:{param}`
                // path everywhere (graph, links, compositor).
                if let Some(rest) = prop_path.strip_prefix("mask:") {
                    let parts: Vec<&str> = rest.splitn(2, ':').collect();
                    if parts.len() == 2 {
                        if let Some(mask) = layer.get_mask(parts[0]) {
                            if let Some(prop) = mask.get_param_property(parts[1]) {
                                return prop.evaluate_at(&tc);
                            }
                        }
                    }
                    return 0.0;
                }
                // Effect scalars share the canonical `effect:{id}:{param}`
                // path everywhere (graph, links, compositor).
                if let Some(rest) = prop_path.strip_prefix("effect:") {
                    let parts: Vec<&str> = rest.splitn(2, ':').collect();
                    if parts.len() == 2 {
                        if let Some(fx) = layer.get_effect(parts[0]) {
                            if let Some(prop) = fx.get_param_property(parts[1]) {
                                return prop.evaluate_at(&tc);
                            }
                            if let project::EffectType::ShaderLab { params, values, .. } =
                                &fx.effect_type
                            {
                                if let Some(p) = params
                                    .iter()
                                    .find(|p| p.name.eq_ignore_ascii_case(parts[1]))
                                {
                                    let v = values
                                        .get(&p.name)
                                        .cloned()
                                        .unwrap_or_else(|| p.default.clone());
                                    match v {
                                        project::ShaderParamValue::Float(f) => return f,
                                        project::ShaderParamValue::Int(i) => return i as f32,
                                        _ => {}
                                    }
                                }
                            }
                            // Color params (incl. stock color slots) read as
                            // the red channel of a modifier graph's base value.
                            if let Some(col) = fx.get_color_property(parts[1]) {
                                return col.evaluate_at(&tc).r;
                            }
                        }
                    }
                }
                0.0
            }
        }
    }

    /// Read the layer's current normalized progression factor ($0.0 \to 1.0$) at the current playhead.
    pub fn get_layer_progression_factor(&self, layer_id: &str) -> f32 {
        let tc = self.clock.timecode();
        self.active_composition()
            .and_then(|c| c.get_layer(layer_id))
            .map(|l| l.progression_factor(&tc))
            .unwrap_or(0.0)
    }

    /// Reset an animatable property to its default value, clearing its keyframes and removing any modifier graph.
    pub fn reset_layer_property(&mut self, layer_id: &str, prop_path: &str) {
        self.checkpoint();
        let comp = match self.active_composition_mut() {
            Some(c) => c,
            None => return,
        };
        let layer = match comp.get_layer_mut(layer_id) {
            Some(l) => l,
            None => return,
        };

        // Remove any modifier graph on this property (canonicalized so
        // scrub-keyed bindings are caught too).
        layer.remove_modifier_graph(&Self::canonical_modifier_path(prop_path));
        // Remove any property link on this property and its aliases
        let _ = layer.remove_property_link(prop_path);
        match prop_path {
            "anchor_x" => {
                let _ = layer.remove_property_link("transform.anchor_point.x");
            }
            "anchor_y" => {
                let _ = layer.remove_property_link("transform.anchor_point.y");
            }
            "pos_x" => {
                let _ = layer.remove_property_link("transform.position.x");
            }
            "pos_y" => {
                let _ = layer.remove_property_link("transform.position.y");
            }
            "scale_x" => {
                let _ = layer.remove_property_link("transform.scale.x");
            }
            "scale_y" => {
                let _ = layer.remove_property_link("transform.scale.y");
            }
            "rotation" => {
                let _ = layer.remove_property_link("transform.rotation");
            }
            "pos_z" => {
                let _ = layer.remove_property_link("transform.position_z");
            }
            "anchor_z" => {
                let _ = layer.remove_property_link("transform.anchor_z");
            }
            "rot_x" => {
                let _ = layer.remove_property_link("transform.rotation_x");
            }
            "rot_y" => {
                let _ = layer.remove_property_link("transform.rotation_y");
            }
            "transform.anchor_point.x" => {
                let _ = layer.remove_property_link("anchor_x");
            }
            "transform.anchor_point.y" => {
                let _ = layer.remove_property_link("anchor_y");
            }
            "transform.position.x" => {
                let _ = layer.remove_property_link("pos_x");
            }
            "transform.position.y" => {
                let _ = layer.remove_property_link("pos_y");
            }
            "transform.scale.x" => {
                let _ = layer.remove_property_link("scale_x");
            }
            "transform.scale.y" => {
                let _ = layer.remove_property_link("scale_y");
            }
            "transform.rotation" => {
                let _ = layer.remove_property_link("rotation");
            }
            "transform.position_z" => {
                let _ = layer.remove_property_link("pos_z");
            }
            "transform.anchor_z" => {
                let _ = layer.remove_property_link("anchor_z");
            }
            "transform.rotation_x" => {
                let _ = layer.remove_property_link("rot_x");
            }
            "transform.rotation_y" => {
                let _ = layer.remove_property_link("rot_y");
            }
            _ => {}
        }

        match prop_path {
            "transform.anchor_point" => {
                layer.transform.anchor_point.reset();
                layer.transform.anchor_point.clear_keyframes();
            }
            "transform.anchor_point.x" | "anchor_x" => {
                let def_x = layer.transform.anchor_point.default_value().x;
                layer.transform.anchor_point.value_mut().x = def_x;
                layer.transform.anchor_point.clear_keyframes();
            }
            "transform.anchor_point.y" | "anchor_y" => {
                let def_y = layer.transform.anchor_point.default_value().y;
                layer.transform.anchor_point.value_mut().y = def_y;
                layer.transform.anchor_point.clear_keyframes();
            }
            "transform.position" => {
                layer.transform.position.reset();
                layer.transform.position.clear_keyframes();
            }
            "transform.position.x" | "pos_x" => {
                let def_x = layer.transform.position.default_value().x;
                layer.transform.position.value_mut().x = def_x;
                layer.transform.position.clear_keyframes();
            }
            "transform.position.y" | "pos_y" => {
                let def_y = layer.transform.position.default_value().y;
                layer.transform.position.value_mut().y = def_y;
                layer.transform.position.clear_keyframes();
            }
            "transform.scale" => {
                layer.transform.scale.reset();
                layer.transform.scale.clear_keyframes();
            }
            "transform.scale.x" | "scale_x" => {
                let def_x = layer.transform.scale.default_value().x;
                layer.transform.scale.value_mut().x = def_x;
                layer.transform.scale.clear_keyframes();
            }
            "transform.scale.y" | "scale_y" => {
                let def_y = layer.transform.scale.default_value().y;
                layer.transform.scale.value_mut().y = def_y;
                layer.transform.scale.clear_keyframes();
            }
            "transform.rotation" | "rotation" => {
                layer.transform.rotation.reset();
                layer.transform.rotation.clear_keyframes();
            }
            "transform.position_z" | "pos_z" => {
                layer.transform.position_z.reset();
                layer.transform.position_z.clear_keyframes();
            }
            "transform.anchor_z" | "anchor_z" => {
                layer.transform.anchor_z.reset();
                layer.transform.anchor_z.clear_keyframes();
            }
            "transform.rotation_x" | "rot_x" => {
                layer.transform.rotation_x.reset();
                layer.transform.rotation_x.clear_keyframes();
            }
            "transform.rotation_y" | "rot_y" => {
                layer.transform.rotation_y.reset();
                layer.transform.rotation_y.clear_keyframes();
            }
            "opacity" => {
                layer.opacity.reset();
                layer.opacity.clear_keyframes();
            }
            "text.font_size" | "font_size" => {
                if let LayerSource::Text {
                    ref mut font_size, ..
                } = layer.source
                {
                    font_size.reset();
                    font_size.clear_keyframes();
                }
            }
            "text.tracking" | "tracking" => {
                if let LayerSource::Text {
                    ref mut tracking, ..
                } = layer.source
                {
                    tracking.reset();
                    tracking.clear_keyframes();
                }
            }
            "text.leading" | "leading" => {
                if let LayerSource::Text {
                    ref mut leading, ..
                } = layer.source
                {
                    leading.reset();
                    leading.clear_keyframes();
                }
            }
            "text.stroke_width" | "stroke_width" => {
                if let LayerSource::Text {
                    ref mut stroke_width,
                    ..
                } = layer.source
                {
                    stroke_width.reset();
                    stroke_width.clear_keyframes();
                }
            }
            "text.baseline_shift" | "baseline_shift" => {
                if let LayerSource::Text {
                    ref mut baseline_shift,
                    ..
                } = layer.source
                {
                    baseline_shift.reset();
                    baseline_shift.clear_keyframes();
                }
            }
            "text.box_width" | "box_width" => {
                if let LayerSource::Text {
                    ref mut box_width, ..
                } = layer.source
                {
                    box_width.reset();
                    box_width.clear_keyframes();
                }
            }
            "text.fill_color" | "fill_color" => {
                if let LayerSource::Text {
                    ref mut fill_color, ..
                } = layer.source
                {
                    fill_color.reset();
                    fill_color.clear_keyframes();
                }
            }
            "text.stroke_color" => {
                if let LayerSource::Text {
                    ref mut stroke_color,
                    ..
                } = layer.source
                {
                    stroke_color.reset();
                    stroke_color.clear_keyframes();
                }
            }
            "solid.color" => {
                if let LayerSource::Solid { ref mut color, .. } = layer.source {
                    color.reset();
                    color.clear_keyframes();
                }
            }
            "shape.fill" => {
                if let LayerSource::Shape { ref mut shape_type } = layer.source {
                    let fill = match shape_type {
                        ShapeType::Rectangle { ref mut fill, .. }
                        | ShapeType::Ellipse { ref mut fill, .. }
                        | ShapeType::Path { ref mut fill, .. } => fill,
                    };
                    fill.reset();
                    fill.clear_keyframes();
                }
            }
            "solid.gradient" => {
                if let LayerSource::Solid {
                    ref mut fill_gradient,
                    ..
                } = layer.source
                {
                    *fill_gradient = None;
                }
            }
            "shape.gradient" => {
                if let LayerSource::Shape { ref mut shape_type } = layer.source {
                    let slot = match shape_type {
                        ShapeType::Rectangle {
                            ref mut fill_gradient,
                            ..
                        }
                        | ShapeType::Ellipse {
                            ref mut fill_gradient,
                            ..
                        }
                        | ShapeType::Path {
                            ref mut fill_gradient,
                            ..
                        } => fill_gradient,
                    };
                    *slot = None;
                }
            }
            "text.fill_gradient" => {
                if let LayerSource::Text {
                    ref mut fill_gradient,
                    ..
                } = layer.source
                {
                    *fill_gradient = None;
                }
            }
            "text.stroke_gradient" => {
                if let LayerSource::Text {
                    ref mut stroke_gradient,
                    ..
                } = layer.source
                {
                    *stroke_gradient = None;
                }
            }
            "shape.rect_width" | "rect_width" | "width" => {
                if let LayerSource::Shape {
                    shape_type: project::ShapeType::Rectangle { ref mut width, .. },
                } = layer.source
                {
                    width.reset();
                    width.clear_keyframes();
                }
            }
            "shape.rect_height" | "rect_height" | "height" => {
                if let LayerSource::Shape {
                    shape_type: project::ShapeType::Rectangle { ref mut height, .. },
                } = layer.source
                {
                    height.reset();
                    height.clear_keyframes();
                }
            }
            "shape.corner_radius" | "corner_radius" => {
                if let LayerSource::Shape {
                    shape_type:
                        project::ShapeType::Rectangle {
                            ref mut corner_radius,
                            ..
                        },
                } = layer.source
                {
                    corner_radius.reset();
                    corner_radius.clear_keyframes();
                }
            }
            "shape.ellipse_rx" | "radius_x" => {
                if let LayerSource::Shape {
                    shape_type:
                        project::ShapeType::Ellipse {
                            ref mut radius_x, ..
                        },
                } = layer.source
                {
                    radius_x.reset();
                    radius_x.clear_keyframes();
                }
            }
            "shape.ellipse_ry" | "radius_y" => {
                if let LayerSource::Shape {
                    shape_type:
                        project::ShapeType::Ellipse {
                            ref mut radius_y, ..
                        },
                } = layer.source
                {
                    radius_y.reset();
                    radius_y.clear_keyframes();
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
                                prop.reset();
                                prop.clear_keyframes();
                            } else if let Some(prop) = fx.get_color_property_mut(param_name) {
                                prop.reset();
                                prop.clear_keyframes();
                            } else if let Some(prop) = fx.get_bool_property_mut(param_name) {
                                prop.reset();
                                prop.clear_keyframes();
                            }
                        }
                    }
                } else if let Some(rest) = prop_path.strip_prefix("mask:") {
                    let parts: Vec<&str> = rest.splitn(2, ':').collect();
                    if parts.len() == 2 {
                        let mask_id = parts[0];
                        let param_name = parts[1];
                        if let Some(mask) = layer.masks.iter_mut().find(|m| m.id == mask_id) {
                            if let Some(prop) = mask.get_param_property_mut(param_name) {
                                prop.reset();
                                prop.clear_keyframes();
                            }
                        }
                    }
                }
            }
        }
    }

    /// Copy a property link `(layer_id, prop_path)` to the clipboard.
    pub fn copy_property_link(&mut self, layer_id: &str, prop_path: &str) {
        let layer_name = self
            .active_composition()
            .and_then(|c| c.get_layer(layer_id))
            .map(|l| l.name.clone())
            .unwrap_or_else(|| "Layer".to_string());
        self.copied_property_link = Some((layer_id.to_string(), prop_path.to_string()));
        self.property_link_toast = Some(format!(
            "Copied with Property Links: {} · {}",
            layer_name, prop_path
        ));
    }

    /// Paste the copied property link to target property on target layer.
    /// Sets value, sets property link, and replicates modifier graph if present. Returns true if pasted.
    pub fn paste_property_link(&mut self, target_layer_id: &str, target_prop_path: &str) -> bool {
        let (src_lid, src_prop) = match &self.copied_property_link {
            Some(pair) => pair.clone(),
            None => return false,
        };

        let src_val = self.get_layer_property_live_value(&src_lid, &src_prop);
        let src_graph = self.get_layer_modifier_graph(&src_lid, &src_prop);

        self.checkpoint();

        if let Some(g) = src_graph {
            self.set_layer_modifier_graph(target_layer_id, target_prop_path, g);
        }

        let comp = match self.active_composition_mut() {
            Some(c) => c,
            None => return false,
        };
        let layer = match comp.get_layer_mut(target_layer_id) {
            Some(l) => l,
            None => return false,
        };

        // Bind the property link on the target layer (canonicalized so
        // scrub-keyed aliases resolve to the same binding everwhere).
        layer.set_property_link(
            Self::canonical_modifier_path(target_prop_path),
            project::PropertyLink::new(&src_lid, &src_prop),
        );

        match target_prop_path {
            "transform.anchor_point.x" | "anchor_x" => {
                layer.transform.anchor_point.value_mut().x = src_val;
            }
            "transform.anchor_point.y" | "anchor_y" => {
                layer.transform.anchor_point.value_mut().y = src_val;
            }
            "transform.anchor_point" => {
                layer
                    .transform
                    .anchor_point
                    .set_value(Vec2::new(src_val, src_val));
            }
            "transform.position.x" | "pos_x" => {
                layer.transform.position.value_mut().x = src_val;
            }
            "transform.position.y" | "pos_y" => {
                layer.transform.position.value_mut().y = src_val;
            }
            "transform.position" => {
                layer
                    .transform
                    .position
                    .set_value(Vec2::new(src_val, src_val));
            }
            "transform.scale.x" | "scale_x" => {
                layer.transform.scale.value_mut().x = src_val;
            }
            "transform.scale.y" | "scale_y" => {
                layer.transform.scale.value_mut().y = src_val;
            }
            "transform.scale" => {
                layer.transform.scale.set_value(Vec2::new(src_val, src_val));
            }
            "transform.rotation" | "rotation" => {
                layer.transform.rotation.set_value(src_val);
            }
            "transform.position_z" | "pos_z" => {
                layer.transform.position_z.set_value(src_val);
            }
            "transform.anchor_z" | "anchor_z" => {
                layer.transform.anchor_z.set_value(src_val);
            }
            "transform.rotation_x" | "rot_x" => {
                layer.transform.rotation_x.set_value(src_val);
            }
            "transform.rotation_y" | "rot_y" => {
                layer.transform.rotation_y.set_value(src_val);
            }
            "opacity" => {
                layer.opacity.set_value(src_val);
            }
            "text.font_size" | "font_size" => {
                if let LayerSource::Text {
                    ref mut font_size, ..
                } = layer.source
                {
                    font_size.set_value(src_val);
                }
            }
            "text.tracking" | "tracking" => {
                if let LayerSource::Text {
                    ref mut tracking, ..
                } = layer.source
                {
                    tracking.set_value(src_val);
                }
            }
            "text.leading" | "leading" => {
                if let LayerSource::Text {
                    ref mut leading, ..
                } = layer.source
                {
                    leading.set_value(src_val);
                }
            }
            "text.stroke_width" | "stroke_width" => {
                if let LayerSource::Text {
                    ref mut stroke_width,
                    ..
                } = layer.source
                {
                    stroke_width.set_value(src_val);
                }
            }
            "text.baseline_shift" | "baseline_shift" => {
                if let LayerSource::Text {
                    ref mut baseline_shift,
                    ..
                } = layer.source
                {
                    baseline_shift.set_value(src_val);
                }
            }
            "text.box_width" | "box_width" => {
                if let LayerSource::Text {
                    ref mut box_width, ..
                } = layer.source
                {
                    box_width.set_value(src_val);
                }
            }
            _ => {
                if let Some(rest) = target_prop_path.strip_prefix("effect:") {
                    let parts: Vec<&str> = rest.splitn(2, ':').collect();
                    if parts.len() == 2 {
                        let fx_id = parts[0];
                        let param_name = parts[1];
                        if let Some(fx) = layer.get_effect_mut(fx_id) {
                            if let Some(prop) = fx.get_param_property_mut(param_name) {
                                prop.set_value(src_val);
                            }
                        }
                    }
                } else if let Some(rest) = target_prop_path.strip_prefix("mask:") {
                    let parts: Vec<&str> = rest.splitn(2, ':').collect();
                    if parts.len() == 2 {
                        let mask_id = parts[0];
                        let param_name = parts[1];
                        if let Some(mask) = layer.masks.iter_mut().find(|m| m.id == mask_id) {
                            if let Some(prop) = mask.get_param_property_mut(param_name) {
                                prop.set_value(src_val);
                            }
                        }
                    }
                }
            }
        }
        true
    }

    /// Remove the property link on a given layer's property path.
    pub fn remove_property_link(&mut self, layer_id: &str, prop_path: &str) {
        self.checkpoint();
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                let _ = layer.remove_property_link(prop_path);
                let _ = layer.remove_property_link(&Self::canonical_modifier_path(prop_path));
                match prop_path {
                    "anchor_x" => {
                        let _ = layer.remove_property_link("transform.anchor_point.x");
                    }
                    "anchor_y" => {
                        let _ = layer.remove_property_link("transform.anchor_point.y");
                    }
                    "pos_x" => {
                        let _ = layer.remove_property_link("transform.position.x");
                    }
                    "pos_y" => {
                        let _ = layer.remove_property_link("transform.position.y");
                    }
                    "scale_x" => {
                        let _ = layer.remove_property_link("transform.scale.x");
                    }
                    "scale_y" => {
                        let _ = layer.remove_property_link("transform.scale.y");
                    }
                    "rotation" => {
                        let _ = layer.remove_property_link("transform.rotation");
                    }
                    "pos_z" => {
                        let _ = layer.remove_property_link("transform.position_z");
                    }
                    "anchor_z" => {
                        let _ = layer.remove_property_link("transform.anchor_z");
                    }
                    "rot_x" => {
                        let _ = layer.remove_property_link("transform.rotation_x");
                    }
                    "rot_y" => {
                        let _ = layer.remove_property_link("transform.rotation_y");
                    }
                    "transform.anchor_point.x" => {
                        let _ = layer.remove_property_link("anchor_x");
                    }
                    "transform.anchor_point.y" => {
                        let _ = layer.remove_property_link("anchor_y");
                    }
                    "transform.position.x" => {
                        let _ = layer.remove_property_link("pos_x");
                    }
                    "transform.position.y" => {
                        let _ = layer.remove_property_link("pos_y");
                    }
                    "transform.scale.x" => {
                        let _ = layer.remove_property_link("scale_x");
                    }
                    "transform.scale.y" => {
                        let _ = layer.remove_property_link("scale_y");
                    }
                    "transform.rotation" => {
                        let _ = layer.remove_property_link("rotation");
                    }
                    "transform.position_z" => {
                        let _ = layer.remove_property_link("pos_z");
                    }
                    "transform.anchor_z" => {
                        let _ = layer.remove_property_link("anchor_z");
                    }
                    "transform.rotation_x" => {
                        let _ = layer.remove_property_link("rot_x");
                    }
                    "transform.rotation_y" => {
                        let _ = layer.remove_property_link("rot_y");
                    }
                    _ => {}
                }
            }
        }
    }

    /// Check if a layer's property is currently driven by a PropertyLink.
    pub fn is_layer_property_linked(&self, layer_id: &str, prop_path: &str) -> bool {
        let comp = match self.active_composition() {
            Some(c) => c,
            None => return false,
        };
        let layer = match comp.get_layer(layer_id) {
            Some(l) => l,
            None => return false,
        };
        if layer.is_property_linked(prop_path) {
            return true;
        }
        if layer.is_property_linked(&Self::canonical_modifier_path(prop_path)) {
            return true;
        }
        match prop_path {
            "anchor_x" => layer.is_property_linked("transform.anchor_point.x"),
            "anchor_y" => layer.is_property_linked("transform.anchor_point.y"),
            "pos_x" => {
                layer.is_property_linked("transform.position.x")
                    || layer.is_property_linked("transform.position")
            }
            "pos_y" => {
                layer.is_property_linked("transform.position.y")
                    || layer.is_property_linked("transform.position")
            }
            "scale_x" => {
                layer.is_property_linked("transform.scale.x")
                    || layer.is_property_linked("transform.scale")
            }
            "scale_y" => {
                layer.is_property_linked("transform.scale.y")
                    || layer.is_property_linked("transform.scale")
            }
            "scale_u" => {
                layer.is_property_linked("transform.scale.x")
                    || layer.is_property_linked("transform.scale")
            }
            "rotation" => layer.is_property_linked("transform.rotation"),
            "transform.anchor_point.x" => layer.is_property_linked("anchor_x"),
            "transform.anchor_point.y" => layer.is_property_linked("anchor_y"),
            "transform.position.x" => {
                layer.is_property_linked("pos_x") || layer.is_property_linked("transform.position")
            }
            "transform.position.y" => {
                layer.is_property_linked("pos_y") || layer.is_property_linked("transform.position")
            }
            "transform.scale.x" => {
                layer.is_property_linked("scale_x") || layer.is_property_linked("transform.scale")
            }
            "transform.scale.y" => {
                layer.is_property_linked("scale_y") || layer.is_property_linked("transform.scale")
            }
            "transform.rotation" => layer.is_property_linked("rotation"),
            "pos_z" => layer.is_property_linked("transform.position_z"),
            "anchor_z" => layer.is_property_linked("transform.anchor_z"),
            "rot_x" => layer.is_property_linked("transform.rotation_x"),
            "rot_y" => layer.is_property_linked("transform.rotation_y"),
            "transform.position_z" => layer.is_property_linked("pos_z"),
            "transform.anchor_z" => layer.is_property_linked("anchor_z"),
            "transform.rotation_x" => layer.is_property_linked("rot_x"),
            "transform.rotation_y" => layer.is_property_linked("rot_y"),
            _ => false,
        }
    }

    /// Retrieve the property link attached to a layer's property, checking aliases.
    pub fn get_layer_property_link(
        &self,
        layer_id: &str,
        prop_path: &str,
    ) -> Option<project::PropertyLink> {
        let comp = self.active_composition()?;
        let layer = comp.get_layer(layer_id)?;
        if let Some(link) = layer.get_property_link(prop_path) {
            return Some(link.clone());
        }
        if let Some(link) = layer.get_property_link(&Self::canonical_modifier_path(prop_path)) {
            return Some(link.clone());
        }
        let alias = match prop_path {
            "anchor_x" => "transform.anchor_point.x",
            "anchor_y" => "transform.anchor_point.y",
            "pos_x" => "transform.position.x",
            "pos_y" => "transform.position.y",
            "scale_x" => "transform.scale.x",
            "scale_y" => "transform.scale.y",
            "scale_u" => "transform.scale.x",
            "rotation" => "transform.rotation",
            "transform.anchor_point.x" => "anchor_x",
            "transform.anchor_point.y" => "anchor_y",
            "transform.position.x" => "pos_x",
            "transform.position.y" => "pos_y",
            "transform.scale.x" => "scale_x",
            "transform.scale.y" => "scale_y",
            "transform.rotation" => "rotation",
            "pos_z" => "transform.position_z",
            "anchor_z" => "transform.anchor_z",
            "rot_x" => "transform.rotation_x",
            "rot_y" => "transform.rotation_y",
            "transform.position_z" => "pos_z",
            "transform.anchor_z" => "anchor_z",
            "transform.rotation_x" => "rot_x",
            "transform.rotation_y" => "rot_y",
            _ => return None,
        };
        layer.get_property_link(alias).cloned()
    }

    /// Read the live value of a layer's property, resolving property links recursively (with cycle detection) if linked.
    pub fn get_layer_property_live_value(&self, layer_id: &str, prop_path: &str) -> f32 {
        // Whole 2D paths (inspector rows, graph footer) surface their X
        // channel; both axes fold through their graphs in `get_layer_live_vec2`.
        if is_whole_transform_path(prop_path) {
            return self.get_layer_live_vec2(layer_id, prop_path).x;
        }
        let mut visited = std::collections::HashSet::new();
        self.resolve_layer_property_live_value_recursive(layer_id, prop_path, &mut visited)
    }

    /// Live 2D transform value at the playhead: whole-path graph fans both
    /// axes, then per-axis graphs override their channel (compositor order).
    pub fn get_layer_live_vec2(&self, layer_id: &str, prop_path: &str) -> Vec2 {
        let axis = |suffix: &str| {
            self.get_layer_property_live_value(layer_id, &format!("{prop_path}{suffix}"))
        };
        Vec2::new(axis(".x"), axis(".y"))
    }

    /// Fold the whole-path 2D graph (`transform.position`, ...) over both
    /// axes so per-axis readers see what the compositor applies first.
    pub(super) fn fold_whole_path_graph(
        &self,
        layer_id: &str,
        whole_path: &str,
        base: Vec2,
        visited: &std::collections::HashSet<(String, String)>,
    ) -> Vec2 {
        let tc = self.clock.timecode();
        let Some(layer) = self
            .active_composition()
            .and_then(|c| c.get_layer(layer_id))
        else {
            return base;
        };
        let Some(mg) = layer.get_modifier_graph(whole_path) else {
            return base;
        };
        let factor = layer.progression_factor(&tc);
        let visited_cell = std::cell::RefCell::new(visited.clone());
        let resolver = |drv_layer: &str, drv_prop: &str| -> f32 {
            self.resolve_layer_property_live_value_recursive(
                drv_layer,
                drv_prop,
                &mut visited_cell.borrow_mut(),
            )
        };
        let (x, y) = mg.evaluate_vec2(base.x, base.y, factor, &resolver);
        Vec2::new(x, y)
    }

    pub(super) fn resolve_layer_property_live_value_recursive(
        &self,
        layer_id: &str,
        prop_path: &str,
        visited: &mut std::collections::HashSet<(String, String)>,
    ) -> f32 {
        let key = (layer_id.to_string(), prop_path.to_string());
        if !visited.insert(key.clone()) {
            return self.get_layer_property_base_value(layer_id, prop_path);
        }

        let base = if let Some(link) = self.get_layer_property_link(layer_id, prop_path) {
            self.resolve_layer_property_live_value_recursive(
                &link.driver_layer_id,
                &link.driver_prop_path,
                visited,
            )
        } else if let Some(whole) = whole_transform_path(prop_path) {
            let tc = self.clock.timecode();
            let raw = self
                .active_composition()
                .and_then(|c| c.get_layer(layer_id))
                .map(|l| match whole {
                    "transform.anchor_point" => l.transform.anchor_point.evaluate_at(&tc),
                    "transform.scale" => l.transform.scale.evaluate_at(&tc),
                    _ => l.transform.position.evaluate_at(&tc),
                })
                .unwrap_or(Vec2::ZERO);
            let v = self.fold_whole_path_graph(layer_id, whole, raw, visited);
            if prop_path.ends_with(".x") {
                v.x
            } else {
                v.y
            }
        } else {
            self.get_layer_property_base_value(layer_id, prop_path)
        };

        let result = if let Some(mg) = self.get_layer_modifier_graph(layer_id, prop_path) {
            let factor = self.get_layer_progression_factor(layer_id);
            let visited_cell = std::cell::RefCell::new(visited.clone());
            let resolver = |drv_layer: &str, drv_prop: &str| -> f32 {
                self.resolve_layer_property_live_value_recursive(
                    drv_layer,
                    drv_prop,
                    &mut visited_cell.borrow_mut(),
                )
            };
            mg.evaluate_with_resolver(base, factor, &resolver)
        } else {
            base
        };
        visited.remove(&key);
        result
    }

    /// Delete all keyframes across all animatable properties of a layer.
    pub fn delete_all_keyframes_on_layer(&mut self, layer_id: &str) {
        self.checkpoint();
        let comp = match self.active_composition_mut() {
            Some(c) => c,
            None => return,
        };
        let layer = match comp.get_layer_mut(layer_id) {
            Some(l) => l,
            None => return,
        };
        layer.transform.position.clear_keyframes();
        layer.transform.anchor_point.clear_keyframes();
        layer.transform.scale.clear_keyframes();
        layer.transform.rotation.clear_keyframes();
        layer.transform.position_z.clear_keyframes();
        layer.transform.anchor_z.clear_keyframes();
        layer.transform.rotation_x.clear_keyframes();
        layer.transform.rotation_y.clear_keyframes();
        layer.opacity.clear_keyframes();
        match &mut layer.source {
            LayerSource::Text {
                text,
                font_size,
                tracking,
                leading,
                stroke_width,
                baseline_shift,
                box_width,
                box_height,
                fill_color,
                ..
            } => {
                text.clear_keyframes();
                font_size.clear_keyframes();
                tracking.clear_keyframes();
                leading.clear_keyframes();
                stroke_width.clear_keyframes();
                baseline_shift.clear_keyframes();
                box_width.clear_keyframes();
                box_height.clear_keyframes();
                fill_color.clear_keyframes();
            }
            LayerSource::Shape { shape_type, .. } => match shape_type {
                project::ShapeType::Rectangle {
                    width,
                    height,
                    corner_radius,
                    stroke,
                    stroke_width,
                    ..
                } => {
                    width.clear_keyframes();
                    height.clear_keyframes();
                    corner_radius.clear_keyframes();
                    stroke.clear_keyframes();
                    stroke_width.clear_keyframes();
                }
                project::ShapeType::Ellipse {
                    radius_x,
                    radius_y,
                    stroke,
                    stroke_width,
                    ..
                } => {
                    radius_x.clear_keyframes();
                    radius_y.clear_keyframes();
                    stroke.clear_keyframes();
                    stroke_width.clear_keyframes();
                }
                _ => {}
            },
            _ => {}
        }
        for effect in &mut layer.effects {
            for decl in effect.declarations() {
                if let Some(prop) = effect.get_param_property_mut(&decl.field) {
                    prop.clear_keyframes();
                }
            }
        }
        for mask in &mut layer.masks {
            mask.path.clear_keyframes();
            mask.opacity.clear_keyframes();
            mask.feather.clear_keyframes();
            mask.expansion.clear_keyframes();
        }
    }

    /// Delete all keyframes on any layer in the active composition referencing this asset.
    pub fn delete_all_keyframes_for_asset(&mut self, asset_id: &str) {
        let matching_layer_ids: Vec<String> = if let Some(comp) = self.active_composition() {
            comp.layers
                .iter()
                .filter_map(|l| match &l.source {
                    LayerSource::Image { asset_id: aid }
                    | LayerSource::Video { asset_id: aid, .. } => {
                        if aid == asset_id || l.name == asset_id || l.id == asset_id {
                            Some(l.id.clone())
                        } else {
                            None
                        }
                    }
                    _ => {
                        if l.name == asset_id || l.id == asset_id {
                            Some(l.id.clone())
                        } else {
                            None
                        }
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        for lid in matching_layer_ids {
            self.delete_all_keyframes_on_layer(&lid);
        }
    }

    /// Delete / remove a layer from the active composition by id.
    pub fn delete_layer(&mut self, layer_id: &str) -> Result<(), String> {
        self.remove_layer_by_id(layer_id)
    }

    /// Seek to the previous keyframe for the given property path on the layer.
    pub fn seek_previous_keyframe(&mut self, layer_id: &str, prop_path: &str) {
        let current_tc = self.clock.timecode();
        let prev_time = {
            let comp = match self.active_composition() {
                Some(c) => c,
                None => return,
            };
            let layer = match comp.get_layer(layer_id) {
                Some(l) => l,
                None => return,
            };
            match prop_path {
                "transform.anchor_point" => layer
                    .transform
                    .anchor_point
                    .previous_keyframe_time(&current_tc),
                "transform.position" => {
                    layer.transform.position.previous_keyframe_time(&current_tc)
                }
                "transform.scale" => layer.transform.scale.previous_keyframe_time(&current_tc),
                "transform.rotation" => {
                    layer.transform.rotation.previous_keyframe_time(&current_tc)
                }
                "transform.position_z" => layer
                    .transform
                    .position_z
                    .previous_keyframe_time(&current_tc),
                "transform.anchor_z" => {
                    layer.transform.anchor_z.previous_keyframe_time(&current_tc)
                }
                "transform.rotation_x" => layer
                    .transform
                    .rotation_x
                    .previous_keyframe_time(&current_tc),
                "transform.rotation_y" => layer
                    .transform
                    .rotation_y
                    .previous_keyframe_time(&current_tc),
                "opacity" => layer.opacity.previous_keyframe_time(&current_tc),
                "text.font_size" => {
                    if let LayerSource::Text { ref font_size, .. } = layer.source {
                        font_size.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.tracking" => {
                    if let LayerSource::Text { ref tracking, .. } = layer.source {
                        tracking.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.leading" => {
                    if let LayerSource::Text { ref leading, .. } = layer.source {
                        leading.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.stroke_width" => {
                    if let LayerSource::Text {
                        ref stroke_width, ..
                    } = layer.source
                    {
                        stroke_width.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.baseline_shift" => {
                    if let LayerSource::Text {
                        ref baseline_shift, ..
                    } = layer.source
                    {
                        baseline_shift.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.box_width" => {
                    if let LayerSource::Text { ref box_width, .. } = layer.source {
                        box_width.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.fill_color" => {
                    if let LayerSource::Text { ref fill_color, .. } = layer.source {
                        fill_color.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.stroke_color" => {
                    if let LayerSource::Text {
                        ref stroke_color, ..
                    } = layer.source
                    {
                        stroke_color.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "solid.color" => {
                    if let LayerSource::Solid { ref color, .. } = layer.source {
                        color.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "shape.fill" => {
                    if let LayerSource::Shape { ref shape_type } = layer.source {
                        let fill = match shape_type {
                            ShapeType::Rectangle { ref fill, .. }
                            | ShapeType::Ellipse { ref fill, .. }
                            | ShapeType::Path { ref fill, .. } => fill,
                        };
                        fill.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "solid.gradient" => {
                    if let LayerSource::Solid {
                        ref fill_gradient, ..
                    } = layer.source
                    {
                        fill_gradient
                            .as_ref()
                            .and_then(|p| p.previous_keyframe_time(&current_tc))
                    } else {
                        None
                    }
                }
                "shape.gradient" => {
                    if let LayerSource::Shape { ref shape_type } = layer.source {
                        let slot = match shape_type {
                            ShapeType::Rectangle {
                                ref fill_gradient, ..
                            }
                            | ShapeType::Ellipse {
                                ref fill_gradient, ..
                            }
                            | ShapeType::Path {
                                ref fill_gradient, ..
                            } => fill_gradient,
                        };
                        slot.as_ref()
                            .and_then(|p| p.previous_keyframe_time(&current_tc))
                    } else {
                        None
                    }
                }
                "text.fill_gradient" => {
                    if let LayerSource::Text {
                        ref fill_gradient, ..
                    } = layer.source
                    {
                        fill_gradient
                            .as_ref()
                            .and_then(|p| p.previous_keyframe_time(&current_tc))
                    } else {
                        None
                    }
                }
                "text.stroke_gradient" => {
                    if let LayerSource::Text {
                        ref stroke_gradient,
                        ..
                    } = layer.source
                    {
                        stroke_gradient
                            .as_ref()
                            .and_then(|p| p.previous_keyframe_time(&current_tc))
                    } else {
                        None
                    }
                }
                "shape.rect_width" => {
                    if let LayerSource::Shape {
                        shape_type: project::ShapeType::Rectangle { ref width, .. },
                    } = layer.source
                    {
                        width.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "shape.rect_height" => {
                    if let LayerSource::Shape {
                        shape_type: project::ShapeType::Rectangle { ref height, .. },
                    } = layer.source
                    {
                        height.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "shape.corner_radius" => {
                    if let LayerSource::Shape {
                        shape_type:
                            project::ShapeType::Rectangle {
                                ref corner_radius, ..
                            },
                    } = layer.source
                    {
                        corner_radius.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "shape.ellipse_rx" => {
                    if let LayerSource::Shape {
                        shape_type: project::ShapeType::Ellipse { ref radius_x, .. },
                    } = layer.source
                    {
                        radius_x.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "shape.ellipse_ry" => {
                    if let LayerSource::Shape {
                        shape_type: project::ShapeType::Ellipse { ref radius_y, .. },
                    } = layer.source
                    {
                        radius_y.previous_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                _ => {
                    if let Some(rest) = prop_path.strip_prefix("effect:") {
                        let parts: Vec<&str> = rest.splitn(2, ':').collect();
                        if parts.len() == 2 {
                            let fx_id = parts[0];
                            let param_name = parts[1];
                            layer.get_effect(fx_id).and_then(|fx| {
                                if let Some(prop) = fx.get_param_property(param_name) {
                                    prop.previous_keyframe_time(&current_tc)
                                } else if let Some(prop) = fx.get_color_property(param_name) {
                                    prop.previous_keyframe_time(&current_tc)
                                } else if let Some(prop) = fx.get_bool_property(param_name) {
                                    prop.previous_keyframe_time(&current_tc)
                                } else {
                                    None
                                }
                            })
                        } else {
                            None
                        }
                    } else if let Some(rest) = prop_path.strip_prefix("mask:") {
                        let parts: Vec<&str> = rest.splitn(2, ':').collect();
                        if parts.len() == 2 {
                            let mask_id = parts[0];
                            let param_name = parts[1];
                            if param_name == "path" {
                                layer
                                    .get_mask(mask_id)
                                    .and_then(|m| m.path.previous_keyframe_time(&current_tc))
                            } else {
                                layer
                                    .get_mask(mask_id)
                                    .and_then(|m| m.get_param_property(param_name))
                                    .and_then(|prop| prop.previous_keyframe_time(&current_tc))
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
            }
        };

        if let Some(tc) = prev_time {
            self.clock.seek(tc);
        }
    }

    /// Seek to the next keyframe for the given property path on the layer.
    pub fn seek_next_keyframe(&mut self, layer_id: &str, prop_path: &str) {
        let current_tc = self.clock.timecode();
        let next_time = {
            let comp = match self.active_composition() {
                Some(c) => c,
                None => return,
            };
            let layer = match comp.get_layer(layer_id) {
                Some(l) => l,
                None => return,
            };
            match prop_path {
                "transform.anchor_point" => {
                    layer.transform.anchor_point.next_keyframe_time(&current_tc)
                }
                "transform.position" => layer.transform.position.next_keyframe_time(&current_tc),
                "transform.scale" => layer.transform.scale.next_keyframe_time(&current_tc),
                "transform.rotation" => layer.transform.rotation.next_keyframe_time(&current_tc),
                "transform.position_z" => {
                    layer.transform.position_z.next_keyframe_time(&current_tc)
                }
                "transform.anchor_z" => layer.transform.anchor_z.next_keyframe_time(&current_tc),
                "transform.rotation_x" => {
                    layer.transform.rotation_x.next_keyframe_time(&current_tc)
                }
                "transform.rotation_y" => {
                    layer.transform.rotation_y.next_keyframe_time(&current_tc)
                }
                "opacity" => layer.opacity.next_keyframe_time(&current_tc),
                "text.font_size" => {
                    if let LayerSource::Text { ref font_size, .. } = layer.source {
                        font_size.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.tracking" => {
                    if let LayerSource::Text { ref tracking, .. } = layer.source {
                        tracking.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.leading" => {
                    if let LayerSource::Text { ref leading, .. } = layer.source {
                        leading.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.stroke_width" => {
                    if let LayerSource::Text {
                        ref stroke_width, ..
                    } = layer.source
                    {
                        stroke_width.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.baseline_shift" => {
                    if let LayerSource::Text {
                        ref baseline_shift, ..
                    } = layer.source
                    {
                        baseline_shift.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.box_width" => {
                    if let LayerSource::Text { ref box_width, .. } = layer.source {
                        box_width.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.fill_color" => {
                    if let LayerSource::Text { ref fill_color, .. } = layer.source {
                        fill_color.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "text.stroke_color" => {
                    if let LayerSource::Text {
                        ref stroke_color, ..
                    } = layer.source
                    {
                        stroke_color.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "solid.color" => {
                    if let LayerSource::Solid { ref color, .. } = layer.source {
                        color.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "shape.fill" => {
                    if let LayerSource::Shape { ref shape_type } = layer.source {
                        let fill = match shape_type {
                            ShapeType::Rectangle { ref fill, .. }
                            | ShapeType::Ellipse { ref fill, .. }
                            | ShapeType::Path { ref fill, .. } => fill,
                        };
                        fill.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "solid.gradient" => {
                    if let LayerSource::Solid {
                        ref fill_gradient, ..
                    } = layer.source
                    {
                        fill_gradient
                            .as_ref()
                            .and_then(|p| p.next_keyframe_time(&current_tc))
                    } else {
                        None
                    }
                }
                "shape.gradient" => {
                    if let LayerSource::Shape { ref shape_type } = layer.source {
                        let slot = match shape_type {
                            ShapeType::Rectangle {
                                ref fill_gradient, ..
                            }
                            | ShapeType::Ellipse {
                                ref fill_gradient, ..
                            }
                            | ShapeType::Path {
                                ref fill_gradient, ..
                            } => fill_gradient,
                        };
                        slot.as_ref()
                            .and_then(|p| p.next_keyframe_time(&current_tc))
                    } else {
                        None
                    }
                }
                "text.fill_gradient" => {
                    if let LayerSource::Text {
                        ref fill_gradient, ..
                    } = layer.source
                    {
                        fill_gradient
                            .as_ref()
                            .and_then(|p| p.next_keyframe_time(&current_tc))
                    } else {
                        None
                    }
                }
                "text.stroke_gradient" => {
                    if let LayerSource::Text {
                        ref stroke_gradient,
                        ..
                    } = layer.source
                    {
                        stroke_gradient
                            .as_ref()
                            .and_then(|p| p.next_keyframe_time(&current_tc))
                    } else {
                        None
                    }
                }
                "shape.rect_width" => {
                    if let LayerSource::Shape {
                        shape_type: project::ShapeType::Rectangle { ref width, .. },
                    } = layer.source
                    {
                        width.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "shape.rect_height" => {
                    if let LayerSource::Shape {
                        shape_type: project::ShapeType::Rectangle { ref height, .. },
                    } = layer.source
                    {
                        height.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "shape.corner_radius" => {
                    if let LayerSource::Shape {
                        shape_type:
                            project::ShapeType::Rectangle {
                                ref corner_radius, ..
                            },
                    } = layer.source
                    {
                        corner_radius.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "shape.ellipse_rx" => {
                    if let LayerSource::Shape {
                        shape_type: project::ShapeType::Ellipse { ref radius_x, .. },
                    } = layer.source
                    {
                        radius_x.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                "shape.ellipse_ry" => {
                    if let LayerSource::Shape {
                        shape_type: project::ShapeType::Ellipse { ref radius_y, .. },
                    } = layer.source
                    {
                        radius_y.next_keyframe_time(&current_tc)
                    } else {
                        None
                    }
                }
                _ => {
                    if let Some(rest) = prop_path.strip_prefix("effect:") {
                        let parts: Vec<&str> = rest.splitn(2, ':').collect();
                        if parts.len() == 2 {
                            let fx_id = parts[0];
                            let param_name = parts[1];
                            layer.get_effect(fx_id).and_then(|fx| {
                                if let Some(prop) = fx.get_param_property(param_name) {
                                    prop.next_keyframe_time(&current_tc)
                                } else if let Some(prop) = fx.get_color_property(param_name) {
                                    prop.next_keyframe_time(&current_tc)
                                } else if let Some(prop) = fx.get_bool_property(param_name) {
                                    prop.next_keyframe_time(&current_tc)
                                } else {
                                    None
                                }
                            })
                        } else {
                            None
                        }
                    } else if let Some(rest) = prop_path.strip_prefix("mask:") {
                        let parts: Vec<&str> = rest.splitn(2, ':').collect();
                        if parts.len() == 2 {
                            let mask_id = parts[0];
                            let param_name = parts[1];
                            if param_name == "path" {
                                layer
                                    .get_mask(mask_id)
                                    .and_then(|m| m.path.next_keyframe_time(&current_tc))
                            } else {
                                layer
                                    .get_mask(mask_id)
                                    .and_then(|m| m.get_param_property(param_name))
                                    .and_then(|prop| prop.next_keyframe_time(&current_tc))
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
            }
        };

        if let Some(tc) = next_time {
            self.clock.seek(tc);
        }
    }

    /// Toggle Timeline Spline / Graph Editor view.
    pub fn toggle_spline_editor(&mut self) {
        self.spline_editor_open = !self.spline_editor_open;
    }

    /// Set the active property inspected in the Spline Editor.
    pub fn set_spline_prop_path(&mut self, path: &str) {
        self.spline_prop_path = path.to_string();
    }

    /// Select active editing tool.
    pub fn select_tool(&mut self, tool: EditorTool) {
        self.active_tool = tool;
    }

    /// Handle 'M' / 'MM' key shortcut (After Effects parity):
    /// - Pressing 'M' reveals the Mask Path property for the selected layer.
    /// - Pressing 'MM' (double-tap within 350ms) reveals ALL mask properties (Path, Feather, Opacity, Expansion).
    ///
    /// Returns `(revealed, is_all)`.
    pub fn handle_m_shortcut(&mut self) -> (bool, bool) {
        let now = std::time::Instant::now();
        let is_double = if let Some(last) = self.last_m_press_time {
            now.duration_since(last) < std::time::Duration::from_millis(350)
        } else {
            false
        };
        self.last_m_press_time = Some(now);
        if is_double {
            self.timeline_masks_reveal_all = true;
            (true, true)
        } else {
            self.timeline_masks_reveal_path = !self.timeline_masks_reveal_path;
            (true, false)
        }
    }

    /// Apply an easing preset (Linear, Ease In, Ease Out, Easy Ease, Hold) to all keyframes
    /// of the specified property path on the layer.
    pub fn set_layer_property_easing(
        &mut self,
        layer_id: &str,
        prop_path: &str,
        easing: EasingPreset,
    ) {
        self.checkpoint();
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
                apply_easing_to_prop(&mut layer.transform.anchor_point, easing)
            }
            "transform.position" | "transform.position.x" | "transform.position.y" => {
                apply_easing_to_prop(&mut layer.transform.position, easing)
            }
            "transform.scale" | "transform.scale.x" | "transform.scale.y" => {
                apply_easing_to_prop(&mut layer.transform.scale, easing)
            }
            "transform.rotation" => apply_easing_to_prop(&mut layer.transform.rotation, easing),
            "transform.position_z" => apply_easing_to_prop(&mut layer.transform.position_z, easing),
            "transform.anchor_z" => apply_easing_to_prop(&mut layer.transform.anchor_z, easing),
            "transform.rotation_x" => apply_easing_to_prop(&mut layer.transform.rotation_x, easing),
            "transform.rotation_y" => apply_easing_to_prop(&mut layer.transform.rotation_y, easing),
            "opacity" => apply_easing_to_prop(&mut layer.opacity, easing),
            _ => {
                if let Some(rest) = prop_path.strip_prefix("effect:") {
                    let parts: Vec<&str> = rest.splitn(2, ':').collect();
                    if parts.len() == 2 {
                        if let Some(fx) = layer.get_effect_mut(parts[0]) {
                            if let Some(prop) = fx.get_param_property_mut(parts[1]) {
                                apply_easing_to_prop(prop, easing);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Return normalized keyframe points `(time_ratio, scalar_value, interpolation)` for the spline graph.
    pub fn get_spline_keyframe_points(
        &self,
        layer_id: &str,
        prop_path: &str,
    ) -> Vec<(f32, f32, project::KeyframeInterpolation)> {
        let comp = match self.active_composition() {
            Some(c) => c,
            None => return Vec::new(),
        };
        let duration = comp.duration_seconds().max(0.01) as f32;
        let layer = match comp.get_layer(layer_id) {
            Some(l) => l,
            None => return Vec::new(),
        };
        let mut pts = Vec::new();
        match prop_path {
            "transform.position" | "transform.position.x" => {
                for kf in layer.transform.position.keyframes() {
                    let t = (kf.time.seconds() as f32 / duration).clamp(0.0, 1.0);
                    pts.push((t, kf.value.x, kf.interpolation));
                }
            }
            "transform.position.y" => {
                for kf in layer.transform.position.keyframes() {
                    let t = (kf.time.seconds() as f32 / duration).clamp(0.0, 1.0);
                    pts.push((t, kf.value.y, kf.interpolation));
                }
            }
            "transform.rotation" => {
                for kf in layer.transform.rotation.keyframes() {
                    let t = (kf.time.seconds() as f32 / duration).clamp(0.0, 1.0);
                    pts.push((t, kf.value, kf.interpolation));
                }
            }
            "transform.position_z"
            | "transform.anchor_z"
            | "transform.rotation_x"
            | "transform.rotation_y" => {
                let prop = match prop_path {
                    "transform.position_z" => &layer.transform.position_z,
                    "transform.anchor_z" => &layer.transform.anchor_z,
                    "transform.rotation_x" => &layer.transform.rotation_x,
                    _ => &layer.transform.rotation_y,
                };
                for kf in prop.keyframes() {
                    let t = (kf.time.seconds() as f32 / duration).clamp(0.0, 1.0);
                    pts.push((t, kf.value, kf.interpolation));
                }
            }
            "transform.scale" | "transform.scale.x" => {
                for kf in layer.transform.scale.keyframes() {
                    let t = (kf.time.seconds() as f32 / duration).clamp(0.0, 1.0);
                    pts.push((t, kf.value.x, kf.interpolation));
                }
            }
            "transform.scale.y" => {
                for kf in layer.transform.scale.keyframes() {
                    let t = (kf.time.seconds() as f32 / duration).clamp(0.0, 1.0);
                    pts.push((t, kf.value.y, kf.interpolation));
                }
            }
            "opacity" => {
                for kf in layer.opacity.keyframes() {
                    let t = (kf.time.seconds() as f32 / duration).clamp(0.0, 1.0);
                    pts.push((t, kf.value, kf.interpolation));
                }
            }
            _ => {}
        }
        pts
    }

    /// Evaluates `sample_count` curve samples across composition duration for spline graph plotting.
    pub fn get_spline_curve_samples(
        &self,
        layer_id: &str,
        prop_path: &str,
        sample_count: usize,
    ) -> Vec<(f32, f32)> {
        let comp = match self.active_composition() {
            Some(c) => c,
            None => return Vec::new(),
        };
        let total_dur = comp.duration_seconds().max(0.01);
        let layer = match comp.get_layer(layer_id) {
            Some(l) => l,
            None => return Vec::new(),
        };
        let samples = sample_count.max(10);
        let mut curve = Vec::with_capacity(samples);
        for i in 0..samples {
            let frac = i as f64 / (samples - 1) as f64;
            let time_sec = frac * total_dur;
            let val = match prop_path {
                "transform.position" | "transform.position.x" => {
                    layer.transform.position.evaluate_at_seconds(time_sec).x
                }
                "transform.position.y" => layer.transform.position.evaluate_at_seconds(time_sec).y,
                "transform.rotation" => layer.transform.rotation.evaluate_at_seconds(time_sec),
                "transform.position_z" => layer.transform.position_z.evaluate_at_seconds(time_sec),
                "transform.anchor_z" => layer.transform.anchor_z.evaluate_at_seconds(time_sec),
                "transform.rotation_x" => layer.transform.rotation_x.evaluate_at_seconds(time_sec),
                "transform.rotation_y" => layer.transform.rotation_y.evaluate_at_seconds(time_sec),
                "transform.scale" | "transform.scale.x" => {
                    layer.transform.scale.evaluate_at_seconds(time_sec).x
                }
                "transform.scale.y" => layer.transform.scale.evaluate_at_seconds(time_sec).y,
                "opacity" => layer.opacity.evaluate_at_seconds(time_sec),
                _ => 0.0,
            };
            curve.push((frac as f32, val));
        }
        curve
    }

    /// Update project and active composition settings (Project Manager).
    pub fn update_project_settings(
        &mut self,
        name: &str,
        width: u32,
        height: u32,
        fps: f64,
        duration_secs: f64,
    ) {
        self.checkpoint();
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            self.project_mut().name = trimmed.to_string();
        }
        if let Some(comp) = self.active_composition_mut() {
            if !trimmed.is_empty() {
                comp.name = trimmed.to_string();
            }
            comp.width = width.clamp(320, 7680);
            comp.height = height.clamp(240, 4320);
            comp.set_frame_rate(fps);
            let frames = (duration_secs * comp.frame_rate).round() as i64;
            comp.duration = project::TimeCode::from_frames(frames, comp.frame_rate);
        }
        self.sync_clock_to_active_composition();
    }

    /// Create a new composition in the project and set it as active (Project Manager).
    pub fn create_composition(
        &mut self,
        name: &str,
        width: u32,
        height: u32,
        fps: f64,
        duration_secs: f64,
    ) -> String {
        self.checkpoint();
        let fps = fps.clamp(1.0, 120.0);
        let frames = (duration_secs * fps).round() as i64;
        let mut counter = self.project.compositions.len() + 1;
        let mut id = format!("comp_{counter}");
        while self.project.compositions.iter().any(|c| c.id == id) {
            counter += 1;
            id = format!("comp_{counter}");
        }
        let duration = project::TimeCode::from_frames(frames, fps);
        let comp = project::Composition::new(
            &id,
            name,
            width.clamp(320, 7680),
            height.clamp(240, 4320),
            fps,
            duration,
        );
        let _ = self.project_mut().add_composition(comp);
        self.active_comp_id = id.clone();
        self.selected_layer_id = None;
        self.sync_clock_to_active_composition();
        id
    }

    /// Switch active composition by ID.
    pub fn set_active_composition(&mut self, comp_id: &str) {
        if self.project.compositions.iter().any(|c| c.id == comp_id) {
            self.active_comp_id = comp_id.to_string();
            self.selected_layer_id = None;
            self.sync_clock_to_active_composition();
        }
    }

    /// Delete a composition by ID (guards against deleting the only composition).
    pub fn delete_composition(&mut self, comp_id: &str) -> Result<(), String> {
        if self.project.compositions.len() <= 1 {
            return Err("Cannot delete the only composition in the project".to_string());
        }
        self.checkpoint();
        self.project_mut().remove_composition(comp_id);
        if self.active_comp_id == comp_id {
            if let Some(first) = self.project.compositions.first() {
                self.active_comp_id = first.id.clone();
                self.selected_layer_id = None;
                self.sync_clock_to_active_composition();
            }
        }
        Ok(())
    }

    /// Set blend mode on the specified layer.
    pub fn set_layer_blend_mode(&mut self, layer_id: &str, mode: BlendMode) {
        self.checkpoint();
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                layer.blend_mode = mode;
            }
        }
    }

    /// Set track matte mode and optional target matte layer ID on the specified layer.
    pub fn set_layer_track_matte(
        &mut self,
        layer_id: &str,
        mode: TrackMatteMode,
        target_id: Option<String>,
    ) {
        // UI mode pickers pass None meaning "mode only": preserve any
        // explicit matte target instead of clearing it (which would
        // silently fall back to the adjacent layer in the evaluator).
        let Some(existing_id) = self
            .active_composition()
            .and_then(|c| c.get_layer(layer_id))
            .map(|l| l.matte_layer_id.clone())
        else {
            return;
        };
        self.checkpoint();
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                layer.set_matte(mode, target_id.or(existing_id));
            }
        }
    }

    /// Set the interpolation mode on every keyframe of a property.
    pub fn set_property_interpolation(
        &mut self,
        layer_id: &str,
        prop_path: &str,
        mode: project::KeyframeInterpolation,
    ) {
        // Validate first: a missing/unanimated property (or one already
        // in this mode) must not push a no-op undo step.
        let needs_change = {
            let Some(comp) = self.active_composition() else {
                return;
            };
            let Some(layer) = comp.get_layer(layer_id) else {
                return;
            };
            let whole_vec2 = match prop_path {
                "transform.position" => Some(
                    layer
                        .transform
                        .position
                        .keyframes()
                        .iter()
                        .any(|k| k.interpolation != mode),
                ),
                "transform.scale" => Some(
                    layer
                        .transform
                        .scale
                        .keyframes()
                        .iter()
                        .any(|k| k.interpolation != mode),
                ),
                "transform.anchor_point" => Some(
                    layer
                        .transform
                        .anchor_point
                        .keyframes()
                        .iter()
                        .any(|k| k.interpolation != mode),
                ),
                _ => None,
            };
            match whole_vec2 {
                Some(v) => v,
                None => match super::graph_prop_read(layer, prop_path) {
                    Some((keys, _)) => keys.iter().any(|k| k.interp != mode),
                    None => false,
                },
            }
        };
        if !needs_change {
            return;
        }
        self.checkpoint();
        let Some(comp) = self.active_composition_mut() else {
            return;
        };
        let Some(layer) = comp.get_layer_mut(layer_id) else {
            return;
        };
        if let Some(prop) = super::graph_prop_mut(layer, prop_path) {
            for kf in prop.keyframes.iter_mut() {
                kf.interpolation = mode;
            }
            return;
        }
        let matched = match prop_path {
            "transform.position" => Some(&mut layer.transform.position),
            "transform.scale" => Some(&mut layer.transform.scale),
            "transform.anchor_point" => Some(&mut layer.transform.anchor_point),
            _ => None,
        };
        if let Some(prop) = matched {
            for kf in prop.keyframes.iter_mut() {
                kf.interpolation = mode;
            }
        }
    }

    /// Set parent layer ID on the specified layer.
    ///
    /// After Effects semantics: any layer can parent any other layer, and
    /// (un)parenting preserves the child's world transform — the layer does
    /// not jump. The child's local position/rotation/scale are recomputed
    /// from `new_parent_world^-1 * child_world` (anchor unchanged).
    /// Rejects self-parenting, missing parents, and parent cycles.
    /// Returns true when the parenting changed.
    pub fn set_layer_parent(&mut self, layer_id: &str, parent_id: Option<String>) -> bool {
        if let Some(ref pid) = parent_id {
            if pid == layer_id {
                return false;
            }
            // Parent must exist; its ancestor chain must not contain the
            // child (otherwise parenting would create a cycle).
            let comp = match self.active_composition() {
                Some(c) => c,
                None => return false,
            };
            if comp.get_layer(pid).is_none() {
                return false;
            }
            let mut cursor: Option<&str> = Some(pid);
            let mut depth = 0;
            while let Some(id) = cursor {
                if id == layer_id {
                    return false;
                }
                depth += 1;
                if depth > 1024 {
                    return false;
                }
                cursor = comp.get_layer(id).and_then(|l| l.parent_id.as_deref());
            }
        }
        // No-op when nothing changes.
        if let Some(comp) = self.active_composition() {
            if let Some(layer) = comp.get_layer(layer_id) {
                if layer.parent_id == parent_id {
                    return false;
                }
            }
        }
        // --- Transform compensation: preserve world transform (zero visual jump) ---
        let child_world = self.layer_world_matrix_fast(layer_id);
        let new_parent_world = match &parent_id {
            Some(pid) => self.layer_world_matrix_fast(pid),
            None => Some(AffineTransform2D::IDENTITY),
        };
        let compensated = match (child_world, new_parent_world) {
            (Some(cw), Some(pw)) => pw.inverse().and_then(|inv_pw| {
                let new_local = if parent_id.is_some() { inv_pw * cw } else { cw };
                let anchor = self
                    .active_composition()
                    .and_then(|c| c.get_layer(layer_id))
                    .map(|l| *l.transform.anchor_point.value())
                    .unwrap_or(Vec2::ZERO);
                AffineTransform2D::decompose_components(new_local, anchor)
            }),
            _ => None,
        };

        // --- Mutation phase (single undo step). ---
        self.checkpoint();
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                if let Some((pos, scale, rot)) = compensated {
                    layer.transform.position.set_value(pos);
                    layer.transform.scale.set_value(scale);
                    layer.transform.rotation.set_value(rot);
                }
                layer.set_parent(parent_id);
            }
        }
        true
    }

    /// Cheap current world matrix for a layer (property reads + matrix
    /// multiplies only — no scene-graph evaluation). Used by gizmo drags so
    /// every mousemove does not pay a full `evaluate_current_frame`.
    /// Returns None on missing layers or parent cycles.
    pub fn layer_world_matrix_fast(&self, layer_id: &str) -> Option<AffineTransform2D> {
        let tc = self.clock.timecode();
        self.layer_world_matrix_at(layer_id, &tc)
    }

    /// Same cheap path at an explicit timecode (motion-path conversion).
    pub fn layer_world_matrix_at(
        &self,
        layer_id: &str,
        tc: &TimeCode,
    ) -> Option<AffineTransform2D> {
        let comp = self.active_composition()?;
        let mut chain: Vec<(Vec2, Vec2, Vec2, f32)> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let mut cursor: Option<&str> = Some(layer_id);
        while let Some(id) = cursor {
            if seen.iter().any(|s| s == id) {
                return None;
            }
            seen.push(id.to_string());
            let layer = comp.get_layer(id)?;
            chain.push(layer.transform.evaluate_at(tc));
            cursor = layer.parent_id.as_deref();
        }
        let mut world = AffineTransform2D::IDENTITY;
        for (anchor, pos, scale, rot) in chain.iter().rev() {
            let local = AffineTransform2D::from_transform_components(*pos, *scale, *rot, *anchor);
            world *= local;
        }
        Some(world)
    }

    /// Current world matrix + anchor for gizmo drag mapping.
    /// Same cheap path as [`Self::layer_world_matrix_fast`].
    pub fn layer_drag_frame(&self, layer_id: &str) -> Option<(AffineTransform2D, Vec2)> {
        let comp = self.active_composition()?;
        let tc = self.clock.timecode();
        let layer = comp.get_layer(layer_id)?;
        let anchor = layer.transform.anchor_point.evaluate_at(&tc);
        Some((self.layer_world_matrix_fast(layer_id)?, anchor))
    }

    /// Map a composition-space point into a layer's local coords (mask and
    /// text-path editing). Returns None for missing layers / cycles /
    /// singular matrices.
    pub fn comp_to_layer_local(&self, layer_id: &str, p: Vec2) -> Option<Vec2> {
        self.layer_world_matrix_fast(layer_id)?
            .inverse()
            .map(|inv| inv.transform_point(p))
    }

    /// Toggle lock state on the specified layer.
    pub fn toggle_layer_lock(&mut self, layer_id: &str) {
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                layer.locked = !layer.locked;
            }
        }
    }

    /// Toggle visibility of the currently selected layer.
    pub fn toggle_selected_layer_visibility(&mut self) {
        self.checkpoint();
        if let Some(id) = self.selected_layer_id.clone() {
            self.toggle_layer_visibility(&id);
        }
    }

    /// Toggle solo state of the currently selected layer.
    pub fn toggle_selected_layer_solo(&mut self) {
        self.checkpoint();
        if let Some(id) = self.selected_layer_id.clone() {
            self.toggle_layer_solo(&id);
        }
    }

    /// Evaluate the current frame of the active composition using the scene graph and layer stack evaluator.
    pub fn evaluate_current_frame(&self) -> Result<EvaluatedStack, String> {
        let graph = SceneGraph::from_project(&self.project, &self.active_comp_id)
            .map_err(|e| format!("Scene graph error: {e:?}"))?;
        let current_tc = self.clock.timecode();
        Ok(self.evaluator.evaluate(&graph, &current_tc))
    }

    /// Set the active editor tool (Move, Hand, Rotate, Pen, Text, shapes).
    pub fn set_tool(&mut self, tool: EditorTool) {
        self.active_tool = tool;
        if tool.is_shape_tool() {
            self.last_shape_tool = tool;
        }
        self.tool_flyout = false;
    }

    /// Cycle to the next variant in the active tool's group (the shape
    /// group rotates rectangle → ellipse → triangle → polygon → star).
    pub fn cycle_shape_tool(&mut self) {
        let next = if self.active_tool.is_shape_tool() {
            self.active_tool.group_next()
        } else {
            self.last_shape_tool
        };
        self.set_tool(next);
    }

    /// Add a new Text layer with given text and optional position.
    pub fn add_text_layer(&mut self, text: &str, pos: Option<Vec2>) -> Result<String, String> {
        self.checkpoint();
        let (_comp_w, _comp_h, frame_rate, duration) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            (comp.width, comp.height, comp.frame_rate, comp.duration)
        };

        let layer_id = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let mut counter = comp.layers.len() + 1;
            let mut id = format!("layer_text_{counter}");
            while comp.get_layer(&id).is_some() {
                counter += 1;
                id = format!("layer_text_{counter}");
            }
            id
        };

        let in_pt = TimeCode::zero(frame_rate);
        let out_pt = duration;
        let font_size = self.tool_font_size.max(1.0);
        let fill_color = self.tool_text_color;
        let mut layer = Layer::text(
            &layer_id,
            if text.is_empty() { "Text Layer" } else { text },
            project::TextLayerArgs {
                text: (text).into(),
                font_family: Self::default_font_family(),
                font_size,
                fill_color,
                in_point: in_pt,
                out_point: out_pt,
            },
        );

        let target_pos = pos.unwrap_or(Vec2::ZERO);
        layer.transform.position.set_value(target_pos);
        // Center the text block on the spawn point: anchor at half of the
        // estimated block size so position (0, 0) lands it in the viewport
        // center like every other new layer (mirrors the viewer estimate).
        let est_w = (text.chars().count().max(1) as f32 * font_size * 0.6 + 40.0).max(100.0);
        let est_h: f32 = (font_size * 1.4 + 20.0).max(40.0);
        layer
            .transform
            .anchor_point
            .set_value(Vec2::new(est_w / 2.0, est_h / 2.0));

        let comp_mut = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        comp_mut
            .insert_layer(0, layer)
            .map_err(|e| format!("Failed to add text layer: {e:?}"))?;

        self.selected_layer_id = Some(layer_id.clone());
        Ok(layer_id)
    }

    /// Add a new Rectangle Shape layer with given dimensions and optional position.
    pub fn add_rectangle_shape_layer(
        &mut self,
        width: f32,
        height: f32,
        pos: Option<Vec2>,
    ) -> Result<String, String> {
        self.checkpoint();
        let (_comp_w, _comp_h, frame_rate, duration) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            (comp.width, comp.height, comp.frame_rate, comp.duration)
        };

        let layer_id = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let mut counter = comp.layers.len() + 1;
            let mut id = format!("layer_rect_{counter}");
            while comp.get_layer(&id).is_some() {
                counter += 1;
                id = format!("layer_rect_{counter}");
            }
            id
        };

        let in_pt = TimeCode::zero(frame_rate);
        let out_pt = duration;
        let fill = self.tool_shape_fill;
        let mut layer = Layer::shape(
            &layer_id,
            "Rectangle Shape",
            ShapeType::Rectangle {
                width: Property::new("Width", width),
                height: Property::new("Height", height),
                corner_radius: Property::new("Corner Radius", 0.0),
                size_linked: true,
                fill: Property::new("Fill", fill),
                fill_gradient: None,
                stroke: Property::new("Stroke", Color::TRANSPARENT),
                stroke_width: Property::new("Stroke Width", 0.0),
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

        let target_pos = pos.unwrap_or(Vec2::ZERO);
        layer.transform.position.set_value(target_pos);
        layer
            .transform
            .anchor_point
            .set_value(Vec2::new(width / 2.0, height / 2.0));

        let comp_mut = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        comp_mut
            .insert_layer(0, layer)
            .map_err(|e| format!("Failed to add rectangle layer: {e:?}"))?;

        self.selected_layer_id = Some(layer_id.clone());
        Ok(layer_id)
    }

    /// Add a new Ellipse Shape layer with given radii and optional position.
    pub fn add_ellipse_shape_layer(
        &mut self,
        radius_x: f32,
        radius_y: f32,
        pos: Option<Vec2>,
    ) -> Result<String, String> {
        self.checkpoint();
        let (_comp_w, _comp_h, frame_rate, duration) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            (comp.width, comp.height, comp.frame_rate, comp.duration)
        };

        let layer_id = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let mut counter = comp.layers.len() + 1;
            let mut id = format!("layer_ellipse_{counter}");
            while comp.get_layer(&id).is_some() {
                counter += 1;
                id = format!("layer_ellipse_{counter}");
            }
            id
        };

        let in_pt = TimeCode::zero(frame_rate);
        let out_pt = duration;
        let fill = self.tool_shape_fill;
        let mut layer = Layer::shape(
            &layer_id,
            "Ellipse Shape",
            ShapeType::Ellipse {
                radius_x: Property::new("Radius X", radius_x),
                radius_y: Property::new("Radius Y", radius_y),
                size_linked: true,
                fill: Property::new("Fill", fill),
                fill_gradient: None,
                stroke: Property::new("Stroke", Color::TRANSPARENT),
                stroke_width: Property::new("Stroke Width", 0.0),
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

        let target_pos = pos.unwrap_or(Vec2::ZERO);
        layer.transform.position.set_value(target_pos);
        layer
            .transform
            .anchor_point
            .set_value(Vec2::new(radius_x, radius_y));

        let comp_mut = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        comp_mut
            .insert_layer(0, layer)
            .map_err(|e| format!("Failed to add ellipse layer: {e:?}"))?;

        self.selected_layer_id = Some(layer_id.clone());
        Ok(layer_id)
    }

    /// Add a Path shape layer from a ready-made [`Path`] (triangle,
    /// polygon, star tools). The path is centered on its own bounding box
    /// so position/anchor behave like the rectangle/ellipse builders.
    pub fn add_path_shape_layer(
        &mut self,
        name: &str,
        path: Path,
        pos: Option<Vec2>,
    ) -> Result<String, String> {
        self.checkpoint();
        let (_comp_w, _comp_h, frame_rate, duration) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            (comp.width, comp.height, comp.frame_rate, comp.duration)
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
        let (min, size) = path
            .frame(0.0)
            .unwrap_or((Vec2::ZERO, Vec2::new(100.0, 100.0)));
        let center_local = Vec2::new(min.x + size.x / 2.0, min.y + size.y / 2.0);
        let mut layer = Layer::shape(
            &layer_id,
            name,
            ShapeType::Path {
                path_data: path.to_svg(),
                fill: Property::new("Fill", self.tool_shape_fill),
                fill_gradient: None,
                stroke: Property::new("Stroke", Color::TRANSPARENT),
                stroke_width: Property::new("Stroke Width", 0.0),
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

        let target_pos = pos.unwrap_or(Vec2::ZERO);
        layer.transform.position.set_value(target_pos);
        layer.transform.anchor_point.set_value(center_local);

        let comp_mut = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        comp_mut
            .insert_layer(0, layer)
            .map_err(|e| format!("Failed to add path layer: {e:?}"))?;

        self.selected_layer_id = Some(layer_id.clone());
        Ok(layer_id)
    }
}
