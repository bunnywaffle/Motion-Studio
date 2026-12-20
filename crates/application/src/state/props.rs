// Split from state.rs (Phase 3): EditorState impl part.
use super::*;

impl EditorState {
    /// Outer-stroke pad of a Rectangle/Ellipse source (0 unless the stroke
    /// is positioned outside the edge, where it lives fully outside).
    /// Mirrors raster StrokePosition::pad.
    pub(crate) fn outer_pad_of(source: &LayerSource) -> f32 {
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
                    },
            } if stroke_position.eq_ignore_ascii_case("outer") => stroke_width.value.max(0.0),
            _ => 0.0,
        }
    }

    /// True when the layer anchor already sits at its drawn-content
    /// center (the default for spawned layers). Size/stroke growth only
    /// auto-recenters the pivot for those layers; deliberate off-center
    /// pivots are left alone.
    pub(crate) fn anchor_at_content_center(&self, layer_id: &str) -> bool {
        let Some(layer) = self
            .active_composition()
            .and_then(|c| c.get_layer(layer_id))
        else {
            return false;
        };
        let center = self.layer_content_center(layer);
        let anchor = layer
            .transform
            .anchor_point
            .evaluate_at(&self.clock.timecode());
        (anchor - center).length() <= 1.0
    }

    /// After the drawn content grew/shrank by delta in local px (the
    /// raster itself already shifted/grew the pixels by delta), shift only
    /// the anchor by the same delta: position stays put, so the drawn
    /// content remains world-fixed while a default-centered pivot tracks
    /// the new drawn center.
    pub(crate) fn recenter_anchor_after_growth(
        &mut self,
        layer_id: &str,
        was_centered: bool,
        delta: Vec2,
    ) {
        if !was_centered || delta.length() <= 0.001 {
            return;
        }
        let anchor = {
            let Some(layer) = self
                .active_composition()
                .and_then(|c| c.get_layer(layer_id))
            else {
                return;
            };
            layer
                .transform
                .anchor_point
                .evaluate_at(&self.clock.timecode())
        };
        self.set_layer_anchor(layer_id, anchor + delta);
    }

    /// Pan-behind snap: move the pivot to the current drawn-content
    /// center while keeping rendered pixels world-fixed. Used where
    /// content is authored point-by-point (pen paths), so the pivot
    /// tracks the bounding-box center as the content grows.
    pub(crate) fn snap_pivot_to_content_center(&mut self, layer_id: &str) {
        let (center, anchor) = {
            let Some(layer) = self
                .active_composition()
                .and_then(|c| c.get_layer(layer_id))
            else {
                return;
            };
            (
                self.layer_content_center(layer),
                layer
                    .transform
                    .anchor_point
                    .evaluate_at(&self.clock.timecode()),
            )
        };
        let d = center - anchor;
        if d.length() > 0.001 {
            self.move_layer_anchor(layer_id, d);
        }
    }

    /// Snapshot (was_centered, center) for straight-text layers only;
    /// text-on-path placement is origin-based and excluded.
    pub(crate) fn text_center_snapshot(&self, layer_id: &str) -> Option<(bool, Vec2)> {
        let layer = self.active_composition()?.get_layer(layer_id)?;
        match &layer.source {
            LayerSource::Text {
                text_path: None, ..
            } => Some((
                self.anchor_at_content_center(layer_id),
                self.layer_content_center(layer),
            )),
            _ => None,
        }
    }

    /// Follow a text-content change: if the pivot was at the old drawn
    /// center, shift only the anchor by the center delta (the raster
    /// redraws ink centered in the resized box).
    pub(crate) fn follow_text_center(&mut self, layer_id: &str, snap: Option<(bool, Vec2)>) {
        let Some((was_centered, old_center)) = snap else {
            return;
        };
        let Some(layer) = self
            .active_composition()
            .and_then(|c| c.get_layer(layer_id))
        else {
            return;
        };
        let new_center = self.layer_content_center(layer);
        self.recenter_anchor_after_growth(layer_id, was_centered, new_center - old_center);
    }
    /// Reset a layer pivot to its content center, keeping pixels in place.
    /// Every new layer already spawns centered; this repairs drifted pivots.
    pub fn reset_layer_anchor_center(&mut self, layer_id: &str) {
        self.checkpoint();
        let (bw, bh) = match self.content_size(layer_id) {
            Some(s) => s,
            None => return,
        };
        let current = {
            let comp = match self.active_composition() {
                Some(c) => c,
                None => return,
            };
            let layer = match comp.get_layer(layer_id) {
                Some(l) => l,
                None => return,
            };
            let current_tc = self.clock.timecode();
            if layer.transform.anchor_point.is_animated() {
                layer.transform.anchor_point.evaluate_at(&current_tc)
            } else {
                layer.transform.anchor_point.value
            }
        };
        let target = Vec2::new(bw / 2.0, bh / 2.0);
        self.move_layer_anchor(layer_id, target - current);
    }

    /// Untransformed content size (layer-local px) behind a layer, mirroring
    /// the viewer estimate so pivots land on the true content center.
    pub fn content_size(&self, layer_id: &str) -> Option<(f32, f32)> {
        let comp = self.active_composition()?;
        let layer = comp.get_layer(layer_id)?;
        Some(match &layer.source {
            LayerSource::Solid { width, height, .. } => (*width as f32, *height as f32),
            LayerSource::Image { asset_id } => {
                if let Some(asset) = self.project.get_asset(asset_id) {
                    let (w, h) = image::image_dimensions(&asset.path).unwrap_or((1920, 1080));
                    (w as f32, h as f32)
                } else {
                    (400.0, 300.0)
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
                text,
                font_size,
                stroke_width,
                ..
            } => {
                let len = text.value.chars().count().max(1) as f32;
                let fs = font_size.value;
                let sw = stroke_width.value.max(0.0);
                (
                    (len * fs * 0.6 + 40.0 + sw * 2.0).max(100.0),
                    (fs * 1.4 + 20.0 + sw * 2.0).max(40.0),
                )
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
                // Path bounds come from the evaluated world box; fall back
                // to the composition center region size here.
                ShapeType::Path { .. } => {
                    let c = self.active_composition()?;
                    (c.width as f32 / 4.0, c.height as f32 / 4.0)
                }
            },
            LayerSource::Adjustment => {
                let c = self.active_composition()?;
                (c.width as f32, c.height as f32)
            }
            _ => (400.0, 300.0),
        })
    }

    /// Set a shape layer fill color.
    pub fn set_layer_shape_fill(&mut self, layer_id: &str, color: Color) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Rectangle { fill, .. },
            }
            | LayerSource::Shape {
                shape_type: ShapeType::Ellipse { fill, .. },
            }
            | LayerSource::Shape {
                shape_type: ShapeType::Path { fill, .. },
            } => {
                fill.set_value(color);
                if fill.is_animated() {
                    fill.add_keyframe(Keyframe::new(current_tc, color));
                }
                Ok(())
            }
            _ => Err("Not a shape layer".to_string()),
        }
    }

    /// Set a shape layer's stroke color (Rectangle, Ellipse, Path).
    pub fn set_layer_shape_stroke(&mut self, layer_id: &str, color: Color) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Rectangle { stroke, .. },
            }
            | LayerSource::Shape {
                shape_type: ShapeType::Ellipse { stroke, .. },
            }
            | LayerSource::Shape {
                shape_type: ShapeType::Path { stroke, .. },
            } => {
                stroke.set_value(color);
                if stroke.is_animated() {
                    stroke.add_keyframe(Keyframe::new(current_tc, color));
                }
                Ok(())
            }
            _ => Err("Not a shape layer".to_string()),
        }
    }

    /// Set a shape layer's stroke width in px (Rectangle, Ellipse, Path).
    pub fn set_layer_shape_stroke_width(
        &mut self,
        layer_id: &str,
        width: f32,
    ) -> Result<(), String> {
        self.checkpoint();
        // Outer strokes grow the drawn box by the pad on every side; a
        // default-centered pivot must follow by the pad delta or the
        // shape visibly drifts as the stroke widens.
        let was_centered = self.anchor_at_content_center(layer_id);
        let pad_before = self
            .active_composition()
            .and_then(|c| c.get_layer(layer_id))
            .map(|l| Self::outer_pad_of(&l.source))
            .unwrap_or(0.0);
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let result = match &mut layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Rectangle { stroke_width, .. },
            }
            | LayerSource::Shape {
                shape_type: ShapeType::Ellipse { stroke_width, .. },
            }
            | LayerSource::Shape {
                shape_type: ShapeType::Path { stroke_width, .. },
            } => {
                stroke_width.set_value(width.max(0.0));
                if stroke_width.is_animated() {
                    stroke_width.add_keyframe(Keyframe::new(current_tc, width.max(0.0)));
                }
                Ok(())
            }
            _ => Err("Not a shape layer".to_string()),
        };
        if result.is_ok() {
            let pad_after = self
                .active_composition()
                .and_then(|c| c.get_layer(layer_id))
                .map(|l| Self::outer_pad_of(&l.source))
                .unwrap_or(pad_before);
            let d = pad_after - pad_before;
            self.recenter_anchor_after_growth(layer_id, was_centered, Vec2::new(d, d));
        }
        result
    }

    /// Set a shape layer's dash pattern field ("dash" | "dash_gap" |
    /// "dash_offset") in px, clamped ≥ 0 (Rectangle, Ellipse, Path).
    pub fn set_layer_shape_dash(
        &mut self,
        layer_id: &str,
        field: &str,
        value: f32,
    ) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let shape = match &mut layer.source {
            LayerSource::Shape { shape_type } => shape_type,
            _ => return Err("Not a shape layer".to_string()),
        };
        let prop = match (shape, field.to_lowercase().as_str()) {
            (ShapeType::Rectangle { dash, .. }, "dash")
            | (ShapeType::Ellipse { dash, .. }, "dash")
            | (ShapeType::Path { dash, .. }, "dash") => dash,
            (ShapeType::Rectangle { dash_gap, .. }, "dash_gap")
            | (ShapeType::Ellipse { dash_gap, .. }, "dash_gap")
            | (ShapeType::Path { dash_gap, .. }, "dash_gap") => dash_gap,
            (ShapeType::Rectangle { dash_offset, .. }, "dash_offset")
            | (ShapeType::Ellipse { dash_offset, .. }, "dash_offset")
            | (ShapeType::Path { dash_offset, .. }, "dash_offset") => dash_offset,
            _ => return Err(format!("Unknown shape dash field {field}")),
        };
        prop.set_value(value.max(0.0));
        if prop.is_animated() {
            prop.add_keyframe(Keyframe::new(current_tc, value.max(0.0)));
        }
        Ok(())
    }

    /// Set a shape layer's line cap ("butt" | "round" | "square";
    /// Rectangle, Ellipse, Path). Unknown values fall back to round.
    pub fn set_layer_shape_line_cap(&mut self, layer_id: &str, value: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let clean = match value.to_lowercase().as_str() {
            "butt" => "butt",
            "square" => "square",
            _ => "round",
        }
        .to_string();
        match &mut layer.source {
            LayerSource::Shape {
                shape_type:
                    ShapeType::Rectangle { line_cap, .. }
                    | ShapeType::Ellipse { line_cap, .. }
                    | ShapeType::Path { line_cap, .. },
            } => {
                *line_cap = clean;
                Ok(())
            }
            _ => Err("Not a shape layer".to_string()),
        }
    }

    /// Set a shape layer's line join ("miter" | "round" | "bevel";
    /// Rectangle, Ellipse, Path). Unknown values fall back to round.
    pub fn set_layer_shape_line_join(&mut self, layer_id: &str, value: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let clean = match value.to_lowercase().as_str() {
            "miter" => "miter",
            "bevel" => "bevel",
            _ => "round",
        }
        .to_string();
        match &mut layer.source {
            LayerSource::Shape {
                shape_type:
                    ShapeType::Rectangle { line_join, .. }
                    | ShapeType::Ellipse { line_join, .. }
                    | ShapeType::Path { line_join, .. },
            } => {
                *line_join = clean;
                Ok(())
            }
            _ => Err("Not a shape layer".to_string()),
        }
    }

    /// Set a shape layer's stroke position ("inner" | "center" | "outer";
    /// Rectangle, Ellipse, Path). Unknown values fall back to center.
    pub fn set_layer_shape_stroke_position(
        &mut self,
        layer_id: &str,
        value: &str,
    ) -> Result<(), String> {
        self.checkpoint();
        let was_centered = self.anchor_at_content_center(layer_id);
        let pad_before = self
            .active_composition()
            .and_then(|c| c.get_layer(layer_id))
            .map(|l| Self::outer_pad_of(&l.source))
            .unwrap_or(0.0);
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let clean = match value.to_lowercase().as_str() {
            "inner" => "inner",
            "outer" => "outer",
            _ => "center",
        }
        .to_string();
        let result = match &mut layer.source {
            LayerSource::Shape {
                shape_type:
                    ShapeType::Rectangle {
                        stroke_position, ..
                    }
                    | ShapeType::Ellipse {
                        stroke_position, ..
                    }
                    | ShapeType::Path {
                        stroke_position, ..
                    },
            } => {
                *stroke_position = clean;
                Ok(())
            }
            _ => Err("Not a shape layer".to_string()),
        };
        if result.is_ok() {
            let pad_after = self
                .active_composition()
                .and_then(|c| c.get_layer(layer_id))
                .map(|l| Self::outer_pad_of(&l.source))
                .unwrap_or(pad_before);
            let d = pad_after - pad_before;
            self.recenter_anchor_after_growth(layer_id, was_centered, Vec2::new(d, d));
        }
        result
    }

    /// Mutable width-profile points of a shape layer (Rectangle, Ellipse,
    /// Path). Returns false for other sources.
    pub(super) fn shape_profile_mut(layer: &mut Layer) -> Option<&mut Vec<project::ProfilePoint>> {
        match &mut layer.source {
            LayerSource::Shape {
                shape_type:
                    ShapeType::Rectangle { width_profile, .. }
                    | ShapeType::Ellipse { width_profile, .. }
                    | ShapeType::Path { width_profile, .. },
            } => Some(width_profile),
            _ => None,
        }
    }

    /// Keep profile points sorted by `x` (the sampler assumes it).
    pub(super) fn sort_profile(points: &mut [project::ProfilePoint]) {
        points.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
    }

    /// Move a width-profile point (drag path: no checkpoint, the gesture
    /// owner checkpoints on press). Clamps x to 0..1, y to 0..2, re-sorts,
    /// and returns the point's new index.
    pub fn set_shape_profile_point(
        &mut self,
        layer_id: &str,
        index: usize,
        x: f32,
        y: f32,
    ) -> Result<usize, String> {
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let points =
            Self::shape_profile_mut(layer).ok_or_else(|| "Not a shape layer".to_string())?;
        {
            let slot = points
                .get_mut(index)
                .ok_or_else(|| format!("Profile point {index} out of range"))?;
            slot.x = x.clamp(0.0, 1.0);
            slot.y = y.clamp(0.0, 2.0);
        }
        Self::sort_profile(points);
        let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 2.0));
        Ok(points
            .iter()
            .position(|p| (p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-6)
            .unwrap_or(index))
    }

    /// Add a width-profile point (one undo step), keeping sort order.
    /// Returns the new point's index.
    pub fn add_shape_profile_point(
        &mut self,
        layer_id: &str,
        x: f32,
        y: f32,
    ) -> Result<usize, String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let points =
            Self::shape_profile_mut(layer).ok_or_else(|| "Not a shape layer".to_string())?;
        points.push(project::ProfilePoint::new(
            x.clamp(0.0, 1.0),
            y.clamp(0.0, 2.0),
        ));
        Self::sort_profile(points);
        let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 2.0));
        Ok(points
            .iter()
            .position(|p| (p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-6)
            .unwrap_or(0))
    }

    /// Remove a width-profile point (one undo step).
    pub fn remove_shape_profile_point(
        &mut self,
        layer_id: &str,
        index: usize,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let points =
            Self::shape_profile_mut(layer).ok_or_else(|| "Not a shape layer".to_string())?;
        if index >= points.len() {
            return Err(format!("Profile point {index} out of range"));
        }
        points.remove(index);
        Ok(())
    }

    /// Clear the width profile back to uniform (one undo step).
    pub fn reset_shape_profile(&mut self, layer_id: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let points =
            Self::shape_profile_mut(layer).ok_or_else(|| "Not a shape layer".to_string())?;
        points.clear();
        Ok(())
    }

    /// Mutable tone-curve points of a Curves effect.
    pub(super) fn effect_curve_mut<'a>(
        comp: &'a mut project::Composition,
        layer_id: &str,
        eff_id: &str,
    ) -> Result<&'a mut Vec<project::ProfilePoint>, String> {
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let effect = layer
            .get_effect_mut(eff_id)
            .ok_or_else(|| format!("Effect {eff_id} not found on layer"))?;
        match &mut effect.effect_type {
            project::EffectType::Curves { curve } => Ok(curve),
            _ => Err(format!("Effect {eff_id} has no tone curve")),
        }
    }

    /// Keep curve points sorted by `x`.
    pub(super) fn sort_curve(points: &mut [project::ProfilePoint]) {
        points.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
    }

    /// Move a tone-curve point (drag path: no checkpoint). Clamps x/y to
    /// 0..1, re-sorts, returns the new index.
    pub fn set_effect_curve_point(
        &mut self,
        layer_id: &str,
        eff_id: &str,
        index: usize,
        x: f32,
        y: f32,
    ) -> Result<usize, String> {
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let points = Self::effect_curve_mut(comp, layer_id, eff_id)?;
        {
            let slot = points
                .get_mut(index)
                .ok_or_else(|| format!("Curve point {index} out of range"))?;
            slot.x = x.clamp(0.0, 1.0);
            slot.y = y.clamp(0.0, 1.0);
        }
        Self::sort_curve(points);
        let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        Ok(points
            .iter()
            .position(|p| (p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-6)
            .unwrap_or(index))
    }

    /// Add a tone-curve point (one undo step). Returns the new index.
    pub fn add_effect_curve_point(
        &mut self,
        layer_id: &str,
        eff_id: &str,
        x: f32,
        y: f32,
    ) -> Result<usize, String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let points = Self::effect_curve_mut(comp, layer_id, eff_id)?;
        points.push(project::ProfilePoint::new(
            x.clamp(0.0, 1.0),
            y.clamp(0.0, 1.0),
        ));
        Self::sort_curve(points);
        let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        Ok(points
            .iter()
            .position(|p| (p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-6)
            .unwrap_or(0))
    }

    /// Remove a tone-curve point (one undo step).
    pub fn remove_effect_curve_point(
        &mut self,
        layer_id: &str,
        eff_id: &str,
        index: usize,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let points = Self::effect_curve_mut(comp, layer_id, eff_id)?;
        if index >= points.len() {
            return Err(format!("Curve point {index} out of range"));
        }
        points.remove(index);
        Ok(())
    }

    /// Clear the tone curve back to linear (one undo step).
    pub fn reset_effect_curve(&mut self, layer_id: &str, eff_id: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let points = Self::effect_curve_mut(comp, layer_id, eff_id)?;
        points.clear();
        Ok(())
    }

    /// Toggle linked Size editing on a Rectangle/Ellipse shape layer.
    pub fn set_layer_shape_size_linked(
        &mut self,
        layer_id: &str,
        linked: bool,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        match &mut layer.source {
            LayerSource::Shape {
                shape_type:
                    ShapeType::Rectangle { size_linked, .. } | ShapeType::Ellipse { size_linked, .. },
            } => {
                *size_linked = linked;
                Ok(())
            }
            _ => Err("Not a rectangle/ellipse shape layer".to_string()),
        }
    }
    /// `"text_fill"` / `"text_stroke"` (Text), `"shape_fill"` (Shape),
    /// `"solid_color"` (Solid). Errors when the key doesn't fit the source.
    /// Mutable access to a layer's fill-gradient slot by picker key:
    pub(super) fn fill_gradient_slot_mut<'a>(
        layer: &'a mut Layer,
        key: &str,
    ) -> Result<&'a mut Option<Property<FillGradient>>, String> {
        let lid = layer.id.clone();
        match &mut layer.source {
            LayerSource::Text {
                fill_gradient,
                stroke_gradient,
                ..
            } => match key {
                "text_fill" => Ok(fill_gradient),
                "text_stroke" => Ok(stroke_gradient),
                _ => Err(format!("Fill key {key} is not on Text layer {lid}")),
            },
            LayerSource::Shape {
                shape_type:
                    ShapeType::Rectangle { fill_gradient, .. }
                    | ShapeType::Ellipse { fill_gradient, .. }
                    | ShapeType::Path { fill_gradient, .. },
            } => match key {
                "shape_fill" => Ok(fill_gradient),
                _ => Err(format!("Fill key {key} is not on Shape layer {lid}")),
            },
            LayerSource::Solid { fill_gradient, .. } => match key {
                "solid_color" => Ok(fill_gradient),
                _ => Err(format!("Fill key {key} is not on Solid layer {lid}")),
            },
            _ => Err(format!("Layer {lid} has no gradient fill slot for {key}")),
        }
    }

    /// Read a layer's committed fill gradient (the panel renders from this;
    /// its local maps are only defaults before the first commit).
    pub fn layer_fill_gradient(&self, layer_id: &str, key: &str) -> Option<FillGradient> {
        let comp = self.active_composition()?;
        let layer = comp.get_layer(layer_id)?;
        match (&layer.source, key) {
            (LayerSource::Text { fill_gradient, .. }, "text_fill") => {
                fill_gradient.as_ref().map(|p| p.value.clone())
            }
            (
                LayerSource::Text {
                    stroke_gradient, ..
                },
                "text_stroke",
            ) => stroke_gradient.as_ref().map(|p| p.value.clone()),
            (
                LayerSource::Shape {
                    shape_type:
                        ShapeType::Rectangle { fill_gradient, .. }
                        | ShapeType::Ellipse { fill_gradient, .. }
                        | ShapeType::Path { fill_gradient, .. },
                },
                "shape_fill",
            ) => fill_gradient.as_ref().map(|p| p.value.clone()),
            (LayerSource::Solid { fill_gradient, .. }, "solid_color") => {
                fill_gradient.as_ref().map(|p| p.value.clone())
            }
            _ => None,
        }
    }

    /// Commit a whole fill gradient (one undo step). `None` clears back to
    /// the solid color.
    pub fn set_layer_fill_gradient(
        &mut self,
        layer_id: &str,
        key: &str,
        gradient: Option<FillGradient>,
    ) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let slot = Self::fill_gradient_slot_mut(layer, key)?;
        match gradient {
            None => {
                *slot = None;
            }
            Some(g) => match slot {
                Some(prop) => {
                    if prop.is_animated() {
                        prop.add_keyframe(Keyframe::new(current_tc, g.clone()));
                    }
                    prop.set_value(g);
                }
                empty => {
                    *empty = Some(Property::new(key, g));
                }
            },
        }
        Ok(())
    }

    /// Append a stop; returns its sorted index (one undo step).
    pub fn add_fill_gradient_stop(
        &mut self,
        layer_id: &str,
        key: &str,
        offset: f32,
        color: Color,
    ) -> Result<usize, String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let slot = Self::fill_gradient_slot_mut(layer, key)?;
        let prop = slot.get_or_insert_with(|| {
            Property::new(
                key,
                FillGradient::two_color(Color::WHITE, Color::BLACK, 90.0),
            )
        });
        let at = prop.value.add_stop(offset, color);
        if prop.is_animated() {
            let v = prop.value.clone();
            prop.add_keyframe(Keyframe::new(current_tc, v));
        }
        Ok(at)
    }

    /// Drag a stop to a new offset (no checkpoint: the drag gesture
    /// checkpoints once on press). Returns the stop's new sorted index.
    pub fn move_fill_gradient_stop(
        &mut self,
        layer_id: &str,
        key: &str,
        index: usize,
        offset: f32,
    ) -> Result<usize, String> {
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let slot = Self::fill_gradient_slot_mut(layer, key)?;
        match slot {
            Some(prop) => {
                let at = prop
                    .value
                    .set_stop_offset(index, offset)
                    .ok_or_else(|| format!("Gradient stop {index} out of range"))?;
                if prop.is_animated() {
                    let v = prop.value.clone();
                    prop.add_keyframe(Keyframe::new(current_tc, v));
                }
                Ok(at)
            }
            None => Err("No gradient on this fill".to_string()),
        }
    }

    /// Recolor one stop (one undo step).
    pub fn set_fill_gradient_stop_color(
        &mut self,
        layer_id: &str,
        key: &str,
        index: usize,
        color: Color,
    ) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let slot = Self::fill_gradient_slot_mut(layer, key)?;
        match slot {
            Some(prop) => match prop.value.stops.get_mut(index) {
                Some(stop) => {
                    stop.color = color;
                    if prop.is_animated() {
                        let v = prop.value.clone();
                        prop.add_keyframe(Keyframe::new(current_tc, v));
                    }
                    Ok(())
                }
                None => Err(format!("Gradient stop {index} out of range")),
            },
            None => Err("No gradient on this fill".to_string()),
        }
    }

    /// Delete a stop; refuses to drop below two (one undo step).
    pub fn remove_fill_gradient_stop(
        &mut self,
        layer_id: &str,
        key: &str,
        index: usize,
    ) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let slot = Self::fill_gradient_slot_mut(layer, key)?;
        match slot {
            Some(prop) => {
                if prop.value.stops.len() <= 2 {
                    return Err("A gradient needs at least two stops".to_string());
                }
                let out = prop
                    .value
                    .remove_stop(index)
                    .map(|_| ())
                    .ok_or_else(|| format!("Gradient stop {index} out of range"));
                if prop.is_animated() {
                    let v = prop.value.clone();
                    prop.add_keyframe(Keyframe::new(current_tc, v));
                }
                out
            }
            None => Err("No gradient on this fill".to_string()),
        }
    }

    /// Set the gradient axis in degrees (one undo step).
    pub fn set_fill_gradient_angle(
        &mut self,
        layer_id: &str,
        key: &str,
        angle: f32,
    ) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let slot = Self::fill_gradient_slot_mut(layer, key)?;
        match slot {
            Some(prop) => {
                prop.value.angle = angle;
                if prop.is_animated() {
                    let v = prop.value.clone();
                    prop.add_keyframe(Keyframe::new(current_tc, v));
                }
                Ok(())
            }
            None => Err("No gradient on this fill".to_string()),
        }
    }

    /// Set the gradient projection type (Linear, Radial, Angular).
    pub fn set_fill_gradient_type(
        &mut self,
        layer_id: &str,
        key: &str,
        g_type: GradientType,
    ) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let slot = Self::fill_gradient_slot_mut(layer, key)?;
        match slot {
            Some(prop) => {
                prop.value.gradient_type = g_type;
                if prop.is_animated() {
                    let v = prop.value.clone();
                    prop.add_keyframe(Keyframe::new(current_tc, v));
                }
                Ok(())
            }
            None => Err("No gradient on this fill".to_string()),
        }
    }

    /// Mirror all stop offsets end-for-end (one undo step).
    pub fn reverse_fill_gradient(&mut self, layer_id: &str, key: &str) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let slot = Self::fill_gradient_slot_mut(layer, key)?;
        match slot {
            Some(prop) => {
                let rev = prop.value.reversed();
                if prop.is_animated() {
                    prop.add_keyframe(Keyframe::new(current_tc, rev.clone()));
                }
                prop.set_value(rev);
                Ok(())
            }
            None => Err("No gradient on this fill".to_string()),
        }
    }

    /// Set a color field on an effect (`color_a` / `color_b` / `color`).
    /// Used by checker, gradient, and outline swatches.
    pub fn set_effect_color(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        field: &str,
        color: Color,
    ) -> Result<(), String> {
        self.checkpoint();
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
        if effect.set_color_value(field, color) || effect.set_stock_color(field, color) {
            if let Some(prop) = effect.get_color_property_mut(field) {
                if prop.is_animated() {
                    prop.add_keyframe(Keyframe::new(current_tc, color));
                }
            }
            Ok(())
        } else {
            Err(format!(
                "Color field {field} not found on effect {effect_id}"
            ))
        }
    }

    /// Set a named enum option by index on an effect (Tiler layout/cell).
    pub fn set_effect_enum(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        field: &str,
        index: usize,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let effect = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        if effect.set_enum_value(field, index) {
            Ok(())
        } else {
            Err(format!(
                "Enum field {field} not found on effect {effect_id}"
            ))
        }
    }

    /// Set a named boolean flag on an effect (Tiler mirror).
    pub fn set_effect_bool(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        field: &str,
        value: bool,
    ) -> Result<(), String> {
        self.checkpoint();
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
        if effect.set_bool_value(field, value) {
            if let Some(prop) = effect.get_bool_property_mut(field) {
                if prop.is_animated() {
                    prop.add_keyframe(Keyframe::new(current_tc, value));
                }
            }
            Ok(())
        } else {
            Err(format!(
                "Bool field {field} not found on effect {effect_id}"
            ))
        }
    }

    /// Set one stock scalar param to an absolute value (live drag: the
    /// grab site checkpoints, mirroring mask handle drags). Used by
    /// viewport gizmos (corner pin) that compute targets, not deltas.
    pub fn move_stock_param_live(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        param_name: &str,
        value: f32,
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
        match effect.get_param_property_mut(param_name) {
            Some(prop) => {
                prop.set_value(value);
                if prop.is_animated() {
                    prop.add_keyframe(Keyframe::new(current_tc, value));
                }
                Ok(())
            }
            None => Err(format!(
                "Parameter {param_name} not found on effect {effect_id}"
            )),
        }
    }

    /// Move one warp lattice pin (live drag: the grab site checkpoints,
    /// mirroring mask handle drags). Empty grids materialize as identity.
    pub fn move_warp_pin_live(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        index: usize,
        dx: f32,
        dy: f32,
    ) -> Result<(), String> {
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let effect = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        match &mut effect.effect_type {
            EffectType::Warp { pins, .. } => {
                // Grow on demand (overlay only addresses live grid cells);
                // shrinking keeps tail offsets so regrowing restores them.
                while pins.len() <= index {
                    pins.push(WarpPin::default());
                }
                pins[index] = WarpPin::new(dx, dy);
                Ok(())
            }
            _ => Err(format!("Effect {effect_id} is not a Warp")),
        }
    }

    /// Add a puppet pin at layer-local content coords (double-click).
    /// Pin offsets start identity; keyframe tracks arm on first drag.
    pub fn add_puppet_pin(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        x: f32,
        y: f32,
    ) -> Result<usize, String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let effect = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        match &mut effect.effect_type {
            EffectType::Puppet { pins, .. } => {
                pins.push(project::PuppetPin::new(x, y));
                Ok(pins.len() - 1)
            }
            _ => Err(format!("Effect {effect_id} is not a Puppet warp")),
        }
    }

    /// Delete a puppet pin by index (right-click).
    pub fn remove_puppet_pin(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        index: usize,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let effect = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        match &mut effect.effect_type {
            EffectType::Puppet { pins, .. } => {
                if index >= pins.len() {
                    return Err(format!(
                        "Puppet pin {index} out of range on effect {effect_id}"
                    ));
                }
                pins.remove(index);
                Ok(())
            }
            _ => Err(format!("Effect {effect_id} is not a Puppet warp")),
        }
    }

    /// Move one puppet pin (live drag: the grab site checkpoints, mirroring
    /// mask handle drags). Commits a playhead keyframe when animated, so
    /// pins are keyframable through the standard property tracks.
    pub fn move_puppet_pin_live(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        index: usize,
        dx: f32,
        dy: f32,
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
        match &mut effect.effect_type {
            EffectType::Puppet { pins, .. } => {
                let pin = pins.get_mut(index).ok_or_else(|| {
                    format!("Puppet pin {index} out of range on effect {effect_id}")
                })?;
                pin.dx.set_value(dx);
                if pin.dx.is_animated() {
                    pin.dx.add_keyframe(Keyframe::new(current_tc, dx));
                }
                pin.dy.set_value(dy);
                if pin.dy.is_animated() {
                    pin.dy.add_keyframe(Keyframe::new(current_tc, dy));
                }
                Ok(())
            }
            _ => Err(format!("Effect {effect_id} is not a Puppet warp")),
        }
    }

    /// Read a Gradient Ramp's working stops (explicit stops, else the
    /// endpoint pair) for the shared gradient editor.
    pub fn effect_gradient_stops(
        &self,
        layer_id: &str,
        effect_id: &str,
    ) -> Result<Vec<project::GradientStop>, String> {
        let comp = self
            .active_composition()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let effect = layer
            .get_effect(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        effect
            .effect_type
            .gradient_ramp_stops()
            .ok_or_else(|| format!("Effect {effect_id} has no gradient"))
    }

    /// Replace a Gradient Ramp's explicit stops (one undo step; fewer than
    /// two clears back to the endpoint pair).
    pub fn set_effect_gradient_stops(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        stops: Vec<project::GradientStop>,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let effect = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        if effect.effect_type.set_gradient_ramp_stops(stops) {
            Ok(())
        } else {
            Err(format!("Effect {effect_id} has no gradient"))
        }
    }

    /// Query the gradient ramp type for an effect.
    pub fn effect_gradient_type(
        &self,
        layer_id: &str,
        effect_id: &str,
    ) -> Result<GradientType, String> {
        let comp = self
            .active_composition()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let effect = layer
            .get_effect(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        effect
            .effect_type
            .gradient_ramp_type()
            .ok_or_else(|| format!("Effect {effect_id} has no gradient"))
    }

    /// Set the gradient ramp type for an effect.
    pub fn set_effect_gradient_type(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        g_type: GradientType,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let effect = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        if effect.effect_type.set_gradient_ramp_type(g_type) {
            Ok(())
        } else {
            Err(format!("Effect {effect_id} has no gradient"))
        }
    }

    /// Append a ramp stop; returns its sorted index (one undo step).
    pub fn add_effect_gradient_stop(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        offset: f32,
        color: Color,
    ) -> Result<usize, String> {
        let mut stops = self.effect_gradient_stops(layer_id, effect_id)?;
        let mut grad = FillGradient {
            stops: std::mem::take(&mut stops),
            angle: 0.0,
            gradient_type: GradientType::Linear,
        };
        let at = grad.add_stop(offset, color);
        self.set_effect_gradient_stops(layer_id, effect_id, grad.stops)?;
        Ok(at)
    }

    /// Drag a ramp stop (no checkpoint: the gesture checkpoints on press).
    /// Returns the stop's new sorted index.
    pub fn move_effect_gradient_stop(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        index: usize,
        offset: f32,
    ) -> Result<usize, String> {
        let mut stops = self.effect_gradient_stops(layer_id, effect_id)?;
        let mut grad = FillGradient {
            stops: std::mem::take(&mut stops),
            angle: 0.0,
            gradient_type: GradientType::Linear,
        };
        let at = grad
            .set_stop_offset(index, offset)
            .ok_or_else(|| format!("Gradient stop {index} out of range"))?;
        // Drag commits skip the undo checkpoint (one step per gesture, taken
        // on press), so write the stops back directly.
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let effect = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        if effect.effect_type.set_gradient_ramp_stops(grad.stops) {
            Ok(at)
        } else {
            Err(format!("Effect {effect_id} has no gradient"))
        }
    }

    /// Recolor one ramp stop (one undo step).
    pub fn set_effect_gradient_stop_color(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        index: usize,
        color: Color,
    ) -> Result<(), String> {
        let mut stops = self.effect_gradient_stops(layer_id, effect_id)?;
        if index >= stops.len() {
            return Err(format!("Gradient stop {index} out of range"));
        }
        stops[index].color = color;
        self.set_effect_gradient_stops(layer_id, effect_id, stops)
    }

    /// Delete a ramp stop; refuses to drop below two (one undo step).
    pub fn remove_effect_gradient_stop(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        index: usize,
    ) -> Result<(), String> {
        let mut stops = self.effect_gradient_stops(layer_id, effect_id)?;
        if stops.len() <= 2 {
            return Err("A gradient needs at least two stops".to_string());
        }
        if index >= stops.len() {
            return Err(format!("Gradient stop {index} out of range"));
        }
        stops.remove(index);
        self.set_effect_gradient_stops(layer_id, effect_id, stops)
    }

    /// Mirror all ramp stops end-for-end (one undo step).
    pub fn reverse_effect_gradient(
        &mut self,
        layer_id: &str,
        effect_id: &str,
    ) -> Result<(), String> {
        let stops = self.effect_gradient_stops(layer_id, effect_id)?;
        let grad = FillGradient {
            stops,
            angle: 0.0,
            gradient_type: GradientType::Linear,
        };
        self.set_effect_gradient_stops(layer_id, effect_id, grad.reversed().stops)
    }

    /// Nudge rotation on the specified layer.
    pub fn nudge_layer_rotation(&mut self, layer_id: &str, ddeg: f32) {
        let current_tc = self.clock.timecode();
        let comp = match self.active_composition_mut() {
            Some(c) => c,
            None => return,
        };
        if let Some(layer) = comp.get_layer_mut(layer_id) {
            let current = if layer.transform.rotation.is_animated() {
                layer.transform.rotation.evaluate_at(&current_tc)
            } else {
                layer.transform.rotation.value
            };
            let new_val = current + ddeg;
            layer.transform.rotation.set_value(new_val);
            if layer.transform.rotation.is_animated() {
                layer
                    .transform
                    .rotation
                    .add_keyframe(Keyframe::new(current_tc, new_val));
            }
        }
    }

    /// Nudge rotation of the selected layer by `ddeg` degrees.
    pub fn nudge_rotation(&mut self, ddeg: f32) {
        if let Some(id) = self.selected_layer_id.clone() {
            self.nudge_layer_rotation(&id, ddeg);
        }
    }

    fn nudge_layer_f32(&mut self, layer_id: &str, prop_path: &str, delta: f32) {
        let current_tc = self.clock.timecode();
        let comp = match self.active_composition_mut() {
            Some(c) => c,
            None => return,
        };
        if let Some(layer) = comp.get_layer_mut(layer_id) {
            if let Some(prop) = super::graph_prop_mut(layer, prop_path) {
                let current = if prop.is_animated() {
                    prop.evaluate_at(&current_tc)
                } else {
                    prop.value
                };
                let new_val = current + delta;
                prop.set_value(new_val);
                if prop.is_animated() {
                    prop.add_keyframe(Keyframe::new(current_tc, new_val));
                }
            }
        }
    }

    /// Nudge 3D position Z on the specified layer.
    pub fn nudge_layer_position_z(&mut self, layer_id: &str, dz: f32) {
        self.nudge_layer_f32(layer_id, "transform.position_z", dz);
    }

    /// Nudge 3D position Z of the selected layer.
    pub fn nudge_position_z(&mut self, dz: f32) {
        if let Some(id) = self.selected_layer_id.clone() {
            self.nudge_layer_position_z(&id, dz);
        }
    }

    /// Nudge 3D anchor Z on the specified layer.
    pub fn nudge_layer_anchor_z(&mut self, layer_id: &str, dz: f32) {
        self.nudge_layer_f32(layer_id, "transform.anchor_z", dz);
    }

    /// Nudge 3D anchor Z of the selected layer.
    pub fn nudge_anchor_z(&mut self, dz: f32) {
        if let Some(id) = self.selected_layer_id.clone() {
            self.nudge_layer_anchor_z(&id, dz);
        }
    }

    /// Nudge X rotation on the specified layer.
    pub fn nudge_layer_rotation_x(&mut self, layer_id: &str, ddeg: f32) {
        self.nudge_layer_f32(layer_id, "transform.rotation_x", ddeg);
    }

    /// Nudge X rotation of the selected layer.
    pub fn nudge_rotation_x(&mut self, ddeg: f32) {
        if let Some(id) = self.selected_layer_id.clone() {
            self.nudge_layer_rotation_x(&id, ddeg);
        }
    }

    /// Nudge Y rotation on the specified layer.
    pub fn nudge_layer_rotation_y(&mut self, layer_id: &str, ddeg: f32) {
        self.nudge_layer_f32(layer_id, "transform.rotation_y", ddeg);
    }

    /// Nudge Y rotation of the selected layer.
    pub fn nudge_rotation_y(&mut self, ddeg: f32) {
        if let Some(id) = self.selected_layer_id.clone() {
            self.nudge_layer_rotation_y(&id, ddeg);
        }
    }

    /// Nudge opacity on the specified layer.
    pub fn nudge_layer_opacity(&mut self, layer_id: &str, dop: f32) {
        let current_tc = self.clock.timecode();
        let comp = match self.active_composition_mut() {
            Some(c) => c,
            None => return,
        };
        if let Some(layer) = comp.get_layer_mut(layer_id) {
            let current = if layer.opacity.is_animated() {
                layer.opacity.evaluate_at(&current_tc)
            } else {
                layer.opacity.value
            };
            let new_val = (current + dop).clamp(0.0, 100.0);
            layer.opacity.set_value(new_val);
            if layer.opacity.is_animated() {
                layer
                    .opacity
                    .add_keyframe(Keyframe::new(current_tc, new_val));
            }
        }
    }

    /// Nudge opacity of the selected layer by `dop` percent.
    pub fn nudge_opacity(&mut self, dop: f32) {
        if let Some(id) = self.selected_layer_id.clone() {
            self.nudge_layer_opacity(&id, dop);
        }
    }

    /// Nudge a timeline value row for an arbitrary layer (After Effects-style
    /// timeline scrubbing — no +/- buttons). `key` is one of `anchor_x`,
    /// `anchor_y`, `pos_x`, `pos_y`, `scale_x`, `scale_y`, `rotation`,
    /// `opacity`, or `fx:<effect_id>:<param>`.
    pub fn nudge_timeline_value(&mut self, layer_id: &str, key: &str, delta: f32) {
        if !delta.is_finite() || delta == 0.0 {
            return;
        }
        match key {
            "anchor_x" => self.nudge_layer_anchor(layer_id, delta, 0.0),
            "anchor_y" => self.nudge_layer_anchor(layer_id, 0.0, delta),
            "pos_x" => self.nudge_layer_position(layer_id, delta, 0.0),
            "pos_y" => self.nudge_layer_position(layer_id, 0.0, delta),
            "scale_x" => self.nudge_layer_scale(layer_id, delta, 0.0),
            "scale_y" => self.nudge_layer_scale(layer_id, 0.0, delta),
            "rotation" => self.nudge_layer_rotation(layer_id, delta),
            "pos_z" => self.nudge_layer_position_z(layer_id, delta),
            "anchor_z" => self.nudge_layer_anchor_z(layer_id, delta),
            "rot_x" => self.nudge_layer_rotation_x(layer_id, delta),
            "rot_y" => self.nudge_layer_rotation_y(layer_id, delta),
            "opacity" => self.nudge_layer_opacity(layer_id, delta),
            _ => {
                if let Some(rest) = key.strip_prefix("fx:") {
                    let parts: Vec<&str> = rest.split(':').collect();
                    if parts.len() >= 2 {
                        let _ = self.nudge_layer_effect_param(layer_id, parts[0], parts[1], delta);
                    }
                } else if let Some(rest) = key.strip_prefix("mask:") {
                    let parts: Vec<&str> = rest.split(':').collect();
                    if parts.len() >= 2 {
                        let _ = self.nudge_mask_param(layer_id, parts[0], parts[1], delta);
                    }
                }
            }
        }
    }

    /// Current value behind a timeline row (prefills keyboard entry).
    /// Accepts the same key universe as [`Self::nudge_timeline_value`].
    pub fn timeline_current_value(&self, layer_id: &str, key: &str) -> Option<f32> {
        let current_tc = self.clock.timecode();
        let comp = self.active_composition()?;
        let layer = comp.get_layer(layer_id)?;
        let eval_vec = |p: &Property<Vec2>| {
            if p.is_animated() {
                p.evaluate_at(&current_tc)
            } else {
                p.value
            }
        };
        let eval_num = |p: &Property<f32>| {
            if p.is_animated() {
                p.evaluate_at(&current_tc)
            } else {
                p.value
            }
        };
        match key {
            "anchor_x" => Some(eval_vec(&layer.transform.anchor_point).x),
            "anchor_y" => Some(eval_vec(&layer.transform.anchor_point).y),
            "pos_x" => Some(eval_vec(&layer.transform.position).x),
            "pos_y" => Some(eval_vec(&layer.transform.position).y),
            "scale_x" => Some(eval_vec(&layer.transform.scale).x),
            "scale_y" => Some(eval_vec(&layer.transform.scale).y),
            "rotation" => Some(eval_num(&layer.transform.rotation)),
            "pos_z" => Some(eval_num(&layer.transform.position_z)),
            "anchor_z" => Some(eval_num(&layer.transform.anchor_z)),
            "rot_x" => Some(eval_num(&layer.transform.rotation_x)),
            "rot_y" => Some(eval_num(&layer.transform.rotation_y)),
            "opacity" => Some(eval_num(&layer.opacity)),
            _ => {
                if let Some(rest) = key.strip_prefix("fx:") {
                    let parts: Vec<&str> = rest.split(':').collect();
                    if parts.len() < 2 {
                        return None;
                    }
                    let prop = layer.get_effect(parts[0])?.get_param_property(parts[1])?;
                    Some(eval_num(prop))
                } else if let Some(rest) = key.strip_prefix("mask:") {
                    let parts: Vec<&str> = rest.split(':').collect();
                    if parts.len() < 2 {
                        return None;
                    }
                    let mask = layer.get_mask(parts[0])?;
                    let prop = mask.get_param_property(parts[1])?;
                    Some(eval_num(prop))
                } else {
                    None
                }
            }
        }
    }
}
