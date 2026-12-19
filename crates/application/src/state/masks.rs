// Split from state.rs (Phase 3): EditorState impl part.
use super::*;

pub struct MaskShapeNumericArgs<'a> {
    pub layer_id: &'a str,
    pub mask_id: &'a str,
    pub kind: MaskShapeKind,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl EditorState {
    // --- Masks (first-class vector masks on the shared Path model) ---

    /// Add a mask with a default centered rectangle path.
    pub fn add_mask_to_layer(&mut self, layer_id: &str) -> Result<String, String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let id = next_mask_id(layer);
        let name = format!("Mask {}", layer.masks.len() + 1);
        layer.masks.push(Mask::new(&id, name));
        Ok(id)
    }

    /// Add a mask wrapping an explicit path (pen / shape interop).
    pub fn add_mask_path_to_layer(
        &mut self,
        layer_id: &str,
        name: &str,
        path: Path,
    ) -> Result<String, String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let id = next_mask_id(layer);
        layer.masks.push(Mask::with_path(&id, name, path));
        Ok(id)
    }

    /// Remove a mask from a layer.
    pub fn remove_layer_mask(&mut self, layer_id: &str, mask_id: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        layer
            .remove_mask(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        if self
            .active_mask_edit
            .as_ref()
            .map(|(_, m)| m == mask_id)
            .unwrap_or(false)
        {
            self.active_mask_edit = None;
        }
        Ok(())
    }

    /// Toggle a mask's enabled state.
    pub fn toggle_mask_enabled(&mut self, layer_id: &str, mask_id: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        mask.toggle_enabled();
        Ok(())
    }

    /// Cycle a mask's combine mode (Add → Subtract → Intersect →
    /// Difference → None).
    pub fn cycle_mask_mode(&mut self, layer_id: &str, mask_id: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        if mask.locked {
            return Err(format!("Mask {mask_id} is locked"));
        }
        mask.mode = mask.mode.cycle();
        Ok(())
    }

    /// Set a mask's combining mode directly (Combobox commit path).
    pub fn set_mask_mode(
        &mut self,
        layer_id: &str,
        mask_id: &str,
        mode: project::MaskMode,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        if mask.locked {
            return Err(format!("Mask {mask_id} is locked"));
        }
        mask.mode = mode;
        Ok(())
    }

    /// Toggle a mask's invert flag.
    pub fn toggle_mask_invert(&mut self, layer_id: &str, mask_id: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        if mask.locked {
            return Err(format!("Mask {mask_id} is locked"));
        }
        mask.invert = !mask.invert;
        Ok(())
    }

    /// Nudge a mask scalar param (opacity / feather / expansion).
    pub fn nudge_mask_param(
        &mut self,
        layer_id: &str,
        mask_id: &str,
        param_name: &str,
        delta: f32,
    ) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        if mask.locked {
            return Err(format!("Mask {mask_id} is locked"));
        }
        if mask.nudge_transform(param_name, delta, &current_tc) {
            return Ok(());
        }
        if let Some(prop) = mask.get_param_property_mut(param_name) {
            let cur = if prop.is_animated() {
                prop.evaluate_at(&current_tc)
            } else {
                prop.value
            };
            let new_val = match param_name.to_lowercase().as_str() {
                "opacity" => (cur + delta).clamp(0.0, 100.0),
                "feather" => (cur + delta).max(0.0),
                "expansion" => (cur + delta).clamp(-500.0, 500.0),
                _ => cur + delta,
            };
            prop.set_value(new_val);
            if prop.is_animated() {
                prop.add_keyframe(Keyframe::new(current_tc, new_val));
            }
            Ok(())
        } else {
            Err(format!("Unknown mask param {param_name}"))
        }
    }

    /// Toggle a mask-path keyframe at the playhead (diamond behavior: adds
    /// the evaluated path, or removes the keyframe sitting at the playhead).
    /// Returns true when a keyframe now exists at the playhead.
    pub fn toggle_mask_path_keyframe_at_current_time(
        &mut self,
        layer_id: &str,
        mask_id: &str,
    ) -> Result<bool, String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        Ok(mask
            .path
            .toggle_keyframe(current_tc, mask.path.evaluate_at(&current_tc)))
    }

    /// Seek the playhead to the neighbouring mask-path keyframe.
    /// `dir < 0` seeks previous, `dir > 0` seeks next. Returns false when
    /// there is no keyframe in that direction.
    pub fn seek_mask_path_keyframe(
        &mut self,
        layer_id: &str,
        mask_id: &str,
        dir: i8,
    ) -> Result<bool, String> {
        let current_tc = self.clock.timecode();
        let next = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            let mask = layer
                .get_mask(mask_id)
                .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
            if dir < 0 {
                mask.path.previous_keyframe_time(&current_tc)
            } else {
                mask.path.next_keyframe_time(&current_tc)
            }
        };
        match next {
            Some(tc) => {
                self.clock.seek(tc);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Rewrite one mask node (checkpointed discrete edit).
    pub fn set_mask_point(
        &mut self,
        layer_id: &str,
        mask_id: &str,
        index: usize,
        pos: Vec2,
    ) -> Result<(), String> {
        self.checkpoint();
        self.move_mask_point_live(layer_id, mask_id, index, pos)
    }

    /// Rewrite one mask node without checkpointing (node drags; the drag
    /// start checkpoints once, same-time keyframes collapse).
    pub fn move_mask_point_live(
        &mut self,
        layer_id: &str,
        mask_id: &str,
        index: usize,
        pos: Vec2,
    ) -> Result<(), String> {
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        let node = mask
            .path
            .value
            .points
            .get_mut(index)
            .ok_or_else(|| format!("Mask node {index} out of range"))?;
        if mask.locked {
            return Err(format!("Mask {mask_id} is locked"));
        }
        node.move_to(pos);
        if mask.path.is_animated() {
            let snapshot = mask.path.value.clone();
            mask.path.add_keyframe(Keyframe::new(current_tc, snapshot));
        }
        Ok(())
    }

    /// Rewrite one mask tangent handle from an absolute tip (checkpointed).
    pub fn set_mask_handle(
        &mut self,
        layer_id: &str,
        mask_id: &str,
        index: usize,
        is_in: bool,
        tip: Vec2,
    ) -> Result<(), String> {
        self.checkpoint();
        self.move_mask_handle_live(layer_id, mask_id, index, is_in, tip)
    }

    /// Rewrite one mask tangent handle without checkpointing (drag path).
    pub fn move_mask_handle_live(
        &mut self,
        layer_id: &str,
        mask_id: &str,
        index: usize,
        is_in: bool,
        tip: Vec2,
    ) -> Result<(), String> {
        self.move_mask_handle_live_internal(layer_id, mask_id, index, is_in, tip, false)
    }

    /// Rewrite one mask tangent handle with Alt breaking (sharp cusp).
    pub fn move_mask_handle_live_break(
        &mut self,
        layer_id: &str,
        mask_id: &str,
        index: usize,
        is_in: bool,
        tip: Vec2,
    ) -> Result<(), String> {
        self.move_mask_handle_live_internal(layer_id, mask_id, index, is_in, tip, true)
    }

    pub(super) fn move_mask_handle_live_internal(
        &mut self,
        layer_id: &str,
        mask_id: &str,
        index: usize,
        is_in: bool,
        tip: Vec2,
        break_tangent: bool,
    ) -> Result<(), String> {
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        let node = mask
            .path
            .value
            .points
            .get_mut(index)
            .ok_or_else(|| format!("Mask node {index} out of range"))?;
        if mask.locked {
            return Err(format!("Mask {mask_id} is locked"));
        }
        if break_tangent {
            node.kind = project::PathPointKind::Corner;
        } else if node.kind == project::PathPointKind::Corner {
            // Dragging handle promotes corner to symmetric Bézier curve
            node.kind = project::PathPointKind::Symmetric;
        }
        if is_in {
            node.set_in_abs(tip);
        } else {
            node.set_out_abs(tip);
        }
        if mask.path.is_animated() {
            let snapshot = mask.path.value.clone();
            mask.path.add_keyframe(Keyframe::new(current_tc, snapshot));
        }
        Ok(())
    }

    /// Delete a mask node (keeps ≥... allows emptying to a moveless path).
    pub fn delete_mask_point(
        &mut self,
        layer_id: &str,
        mask_id: &str,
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
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        if mask.locked {
            return Err(format!("Mask {mask_id} is locked"));
        }
        mask.path
            .value
            .remove_point(index)
            .ok_or_else(|| format!("Mask node {index} out of range"))?;
        if mask.path.is_animated() {
            let snapshot = mask.path.value.clone();
            mask.path.add_keyframe(Keyframe::new(current_tc, snapshot));
        }
        Ok(())
    }

    /// Append a corner node to a mask path.
    pub fn append_mask_point(
        &mut self,
        layer_id: &str,
        mask_id: &str,
        pos: Vec2,
    ) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        if mask.locked {
            return Err(format!("Mask {mask_id} is locked"));
        }
        mask.path.value.line_to(pos);
        if mask.path.is_animated() {
            let snapshot = mask.path.value.clone();
            mask.path.add_keyframe(Keyframe::new(current_tc, snapshot));
        }
        Ok(())
    }

    /// Cycle a mask node's kind (Corner → Smooth → Symmetric → Auto).
    pub fn cycle_mask_point_kind(
        &mut self,
        layer_id: &str,
        mask_id: &str,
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
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        let node = mask
            .path
            .value
            .points
            .get_mut(index)
            .ok_or_else(|| format!("Mask node {index} out of range"))?;
        if mask.locked {
            return Err(format!("Mask {mask_id} is locked"));
        }
        node.convert_to(match node.kind {
            PathPointKind::Corner => PathPointKind::Smooth,
            PathPointKind::Smooth => PathPointKind::Symmetric,
            PathPointKind::Symmetric => PathPointKind::Auto,
            PathPointKind::Auto => PathPointKind::Corner,
        });
        if mask.path.is_animated() {
            let snapshot = mask.path.value.clone();
            mask.path.add_keyframe(Keyframe::new(current_tc, snapshot));
        }
        Ok(())
    }

    /// Close / open a mask path.
    pub fn set_mask_closed(
        &mut self,
        layer_id: &str,
        mask_id: &str,
        closed: bool,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        if mask.locked {
            return Err(format!("Mask {mask_id} is locked"));
        }
        mask.path.value.closed = closed;
        Ok(())
    }

    /// Toggle keyframe animation for a mask scalar param: enables with a
    /// keyframe at the playhead, or clears all keyframes when animated.
    pub fn toggle_mask_param_animation(
        &mut self,
        layer_id: &str,
        mask_id: &str,
        param_name: &str,
    ) -> Result<(), String> {
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        if mask.locked {
            return Err(format!("Mask {mask_id} is locked"));
        }
        if mask.toggle_transform_animation(param_name, current_tc) {
            return Ok(());
        }
        let prop = mask
            .get_param_property_mut(param_name)
            .ok_or_else(|| format!("Unknown mask param {param_name}"))?;
        if prop.is_animated() {
            prop.clear_keyframes();
        } else {
            let val = prop.value;
            prop.add_keyframe(Keyframe::new(current_tc, val));
        }
        Ok(())
    }

    /// Set the viewport Path Editor target (None exits edit mode).
    pub fn set_active_mask_edit(&mut self, target: Option<(String, String)>) {
        self.active_mask_edit = target;
    }

    // --- Mask creation methods (After Effects parity) ---------------------

    /// Rename a mask (blank names fall back to "Mask").
    pub fn rename_mask(&mut self, layer_id: &str, mask_id: &str, name: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        mask.rename(name);
        Ok(())
    }

    /// Lock / unlock a mask (locked masks reject every mutation except
    /// enable/rename/delete).
    pub fn set_mask_locked(
        &mut self,
        layer_id: &str,
        mask_id: &str,
        locked: bool,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        mask.locked = locked;
        Ok(())
    }

    /// Toggle mask locked status.
    pub fn toggle_mask_lock(&mut self, layer_id: &str, mask_id: &str) -> Result<(), String> {
        let is_locked = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            let mask = layer
                .get_mask(mask_id)
                .ok_or_else(|| format!("Mask {mask_id} not found"))?;
            mask.locked
        };
        self.set_mask_locked(layer_id, mask_id, !is_locked)
    }

    /// Delete a mask from a layer (alias for remove_layer_mask).
    pub fn delete_mask(&mut self, layer_id: &str, mask_id: &str) -> Result<(), String> {
        self.remove_layer_mask(layer_id, mask_id)
    }

    /// Rewrite a mask path from a numeric bounding box (the Mask Shape
    /// dialog: Rectangle / Ellipse + explicit x/y/w/h in layer-local px).
    /// Snapshots a keyframe when the path is animated.
    pub fn set_mask_shape_numeric(&mut self, args: MaskShapeNumericArgs<'_>) -> Result<(), String> {
        let MaskShapeNumericArgs {
            layer_id,
            mask_id,
            kind,
            x,
            y,
            w,
            h,
        } = args;
        self.checkpoint();
        let current_tc = self.clock.timecode();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let mask = layer
            .get_mask_mut(mask_id)
            .ok_or_else(|| format!("Mask {mask_id} not found on layer"))?;
        if mask.locked {
            return Err(format!("Mask {mask_id} is locked"));
        }
        mask.path.set_value(kind.path(x, y, w, h));
        if mask.path.is_animated() {
            let snapshot = mask.path.value.clone();
            mask.path.add_keyframe(Keyframe::new(current_tc, snapshot));
        }
        Ok(())
    }

    /// Add a rectangular mask exactly covering the layer's content box
    /// (After Effects: double-click a shape tool → mask the size of the
    /// layer).
    pub fn add_layer_sized_mask(&mut self, layer_id: &str) -> Result<String, String> {
        let (w, h) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            self.layer_content_dims(layer)
        };
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let id = next_mask_id(layer);
        let name = format!("Mask {}", layer.masks.len() + 1);
        layer
            .masks
            .push(Mask::with_path(&id, name, Path::rectangle(0.0, 0.0, w, h)));
        Ok(id)
    }

    /// Add a centered rectangle/ellipse mask (Mask Shape dialog primer:
    /// callers open the numeric dialog right after for exact numbers).
    pub fn add_shaped_mask(
        &mut self,
        layer_id: &str,
        kind: MaskShapeKind,
    ) -> Result<String, String> {
        self.add_shaped_mask_at(layer_id, kind, None, None)
    }

    /// Add a shaped mask (rectangle/ellipse) with optional canvas center position and size.
    pub fn add_shaped_mask_at(
        &mut self,
        layer_id: &str,
        kind: MaskShapeKind,
        comp_center: Option<Vec2>,
        desired_size: Option<(f32, f32)>,
    ) -> Result<String, String> {
        let (w, h) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            self.layer_content_dims(layer)
        };
        let (bw, bh) = match desired_size {
            Some((sw, sh)) => (sw.max(8.0), sh.max(8.0)),
            None => (w.clamp(8.0, 400.0), h.clamp(8.0, 300.0)),
        };
        let (x, y) = match comp_center {
            Some(cc) => {
                let local = self.comp_to_layer_local(layer_id, cc).unwrap_or(cc);
                (local.x - bw / 2.0, local.y - bh / 2.0)
            }
            None => ((w - bw) / 2.0, (h - bh) / 2.0),
        };
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let id = next_mask_id(layer);
        let name = format!("Mask {}", layer.masks.len() + 1);
        let path = kind.path(x, y, bw, bh);
        layer.masks.push(Mask::with_path(&id, name, path));
        self.active_mask_edit = Some((layer_id.to_string(), id.clone()));
        Ok(id)
    }

    /// Content-box dims for a layer in layer-local px (mirrors the raster
    /// estimates so full-size masks line up with pixels).
    pub(super) fn layer_content_dims(&self, layer: &Layer) -> (f32, f32) {
        match &layer.source {
            LayerSource::Solid { width, height, .. } => (*width as f32, *height as f32),
            LayerSource::Image { asset_id } => self
                .project
                .get_asset(asset_id)
                .and_then(|a| image::image_dimensions(&a.path).ok())
                .map(|(w, h)| (w as f32, h as f32))
                .unwrap_or((1920.0, 1080.0)),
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
                text, font_size, ..
            } => {
                let len = text.value.chars().count().max(1) as f32;
                let fs = font_size.value;
                (
                    (len * fs * 0.6 + 40.0).max(100.0),
                    (fs * 1.4 + 20.0).max(40.0),
                )
            }
            LayerSource::Shape { shape_type } => match shape_type {
                ShapeType::Rectangle { width, height, .. } => (width.value, height.value),
                ShapeType::Ellipse {
                    radius_x, radius_y, ..
                } => (radius_x.value * 2.0, radius_y.value * 2.0),
                ShapeType::Path { path_data, .. } => match Path::from_svg(path_data).frame(8.0) {
                    Some((_, size)) => (size.x, size.y),
                    None => (400.0, 300.0),
                },
            },
            LayerSource::NestedComposition { composition_id } => self
                .project
                .get_composition(composition_id)
                .map(|c| (c.width as f32, c.height as f32))
                .unwrap_or((1920.0, 1080.0)),
            _ => self
                .active_composition()
                .map(|c| (c.width as f32, c.height as f32))
                .unwrap_or((1920.0, 1080.0)),
        }
    }

    /// Copy a shape layer's path into a mask on `dst_layer_id` (After
    /// Effects: convert a shape path to a mask path). Coordinates transfer
    /// raw (source-local); reposition afterwards when the layers differ —
    /// the same offset caveat AE documents for path pasting.
    pub fn shape_path_to_mask(
        &mut self,
        src_layer_id: &str,
        dst_layer_id: &str,
    ) -> Result<String, String> {
        let path = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let src = comp
                .get_layer(src_layer_id)
                .ok_or_else(|| format!("Layer {src_layer_id} not found"))?;
            match &src.source {
                LayerSource::Shape { shape_type } => match shape_type {
                    ShapeType::Rectangle { width, height, .. } => {
                        Path::rectangle(0.0, 0.0, width.value, height.value)
                    }
                    ShapeType::Ellipse {
                        radius_x, radius_y, ..
                    } => Path::ellipse(
                        radius_x.value,
                        radius_y.value,
                        radius_x.value,
                        radius_y.value,
                    ),
                    ShapeType::Path { path_data, .. } => Path::from_svg(path_data),
                },
                _ => return Err(format!("Layer {src_layer_id} is not a shape layer")),
            }
        };
        self.add_mask_path_to_layer(dst_layer_id, "Shape Path", path)
    }

    /// Paste a layer's Position keyframes into a new mask path on
    /// `dst_layer_id` (After Effects: motion path → mask path). Each
    /// position sample is mapped from composition space into the
    /// destination's layer space at its own keyframe time.
    pub fn motion_path_to_mask(
        &mut self,
        src_layer_id: &str,
        dst_layer_id: &str,
    ) -> Result<String, String> {
        let current_tc = self.clock.timecode();
        // Snapshot source samples (read-only first for clean borrows).
        let samples: Vec<(TimeCode, Vec2)> = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let src = comp
                .get_layer(src_layer_id)
                .ok_or_else(|| format!("Layer {src_layer_id} not found"))?;
            let keys = src.transform.position.keyframes();
            if keys.is_empty() {
                vec![(current_tc, src.transform.position.value)]
            } else {
                keys.iter().map(|k| (k.time, k.value)).collect()
            }
        };
        if samples.len() < 2 {
            return Err("Need at least 2 position samples for a motion path".to_string());
        }
        // Map into the destination's layer space (per-sample time).
        let mut pts = Vec::with_capacity(samples.len());
        for (tc, comp_pos) in &samples {
            let local = self
                .layer_world_matrix_at(dst_layer_id, tc)
                .and_then(|w| w.inverse())
                .map(|inv| inv.transform_point(*comp_pos))
                .ok_or_else(|| format!("Cannot map into layer {dst_layer_id}"))?;
            pts.push(local);
        }
        let mut path = Path::new();
        for p in pts {
            path.line_to(p);
        }
        // One mask-path keyframe per motion keyframe (all holding the full
        // trajectory shape, exactly like AE's paste result).
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(dst_layer_id)
            .ok_or_else(|| format!("Layer {dst_layer_id} not found"))?;
        let id = next_mask_id(layer);
        let mut mask = Mask::with_path(&id, "Motion Path", path);
        mask.path.set_animated(true);
        for (tc, _) in &samples {
            mask.path
                .add_keyframe(Keyframe::new(*tc, mask.path.value.clone()));
        }
        layer.masks.push(mask);
        Ok(id)
    }
}
