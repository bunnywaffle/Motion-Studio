// Split from state.rs (Phase 3): EditorState impl part.
use super::*;
use std::collections::HashMap;

impl EditorState {
    // --- Undo / redo (snapshot history) ---

    /// Record the current state for undo. Call BEFORE performing a
    /// structural or value mutation (gesture starts, menu actions,
    /// button clicks). Coalesces rapid repeats from the same caller.
    pub fn checkpoint(&mut self) {
        // Gesture-owned undo (color drags): the gesture takes one step on
        // press; per-packet checkpoints would clone the whole project per
        // mouse packet (the color-selector lag) and spam undo history.
        if self.suppress_checkpoint {
            return;
        }
        // Coalesce: skip when identical to the last checkpoint (bursty
        // wheel ticks and drag frames share one undo step). Compare
        // against self before cloning so a coalesced repeat is free.
        // Snapshots share the Arc<Project> (clone-on-write on mutation),
        // so a checkpoint is a refcount bump, not a deep clone.
        if self
            .undo_stack
            .last()
            .map(|e| {
                e.project == self.project
                    && e.active_comp_id == self.active_comp_id
                    && e.selected_layer_id == self.selected_layer_id
            })
            .unwrap_or(false)
        {
            return;
        }
        self.undo_stack.push(HistoryEntry::capture(self));
        if self.undo_stack.len() > 100 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Step back to the last checkpoint. Returns false when empty.
    pub fn undo(&mut self) -> bool {
        let Some(entry) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(HistoryEntry::capture(self));
        entry.restore(self);
        true
    }

    /// Re-apply an undone checkpoint. Returns false when empty.
    pub fn redo(&mut self) -> bool {
        let Some(entry) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(HistoryEntry::capture(self));
        entry.restore(self);
        true
    }

    // --- Project file management ---

    /// Start a fresh project (used by File > New Project). Clears history.
    pub fn new_project(&mut self, name: &str) {
        let clean = if name.trim().is_empty() {
            "Untitled Project"
        } else {
            name.trim()
        };
        self.project = Arc::new(Project::new(
            format!("proj_{}", clean.to_lowercase().replace(' ', "_")),
            clean,
        ));
        let mut comp = Composition::hd_1080p_30fps("comp_main", "Main Composition", 5.0);
        // Seed the same starter layers as a fresh session so a new
        // project never opens empty.
        let fps = 30.0;
        let tc0 = TimeCode::from_frames(0, fps);
        let tc150 = TimeCode::from_frames(150, fps);
        let mut bg = Layer::solid(
            "layer_bg",
            "Background Solid",
            Color::from_hex("#121316").unwrap_or(Color::BLACK),
            1920,
            1080,
            tc0,
            tc150,
        );
        bg.transform.position.set_value(Vec2::ZERO);
        bg.transform.anchor_point.set_value(Vec2::new(960.0, 540.0));
        let _ = comp.add_layer(bg);
        self.project_mut().add_composition(comp).ok();
        self.active_comp_id = "comp_main".to_string();
        self.selected_layer_id = None;
        self.is_playing = false;
        self.clock = PlaybackClock::from_composition(
            self.project.get_composition(&self.active_comp_id).unwrap(),
        );
        self.project_path = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Serialize the project to a JSON file and remember the path.
    pub fn save_project_to(&mut self, path: &std::path::Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(&self.project)
            .map_err(|e| format!("Serialize failed: {e}"))?;
        write_file_atomic(path, &text)?;
        self.project_path = Some(path.to_path_buf());
        self.remember_recent(path);
        Ok(())
    }

    /// Save to the remembered path, or fail when the project is untitled.
    pub fn save_project(&mut self) -> Result<(), String> {
        let path = self
            .project_path
            .clone()
            .ok_or_else(|| "No path yet".to_string())?;
        self.save_project_to(&path)
    }

    /// Load a project JSON file, replacing the session. Clears history.
    pub fn load_project_from(&mut self, path: &std::path::Path) -> Result<(), String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("Read failed: {e}"))?;
        let project: Project =
            serde_json::from_str(&text).map_err(|e| format!("Parse failed: {e}"))?;
        project
            .validate()
            .map_err(|e| format!("Invalid project file: {e}"))?;
        let Some(first) = project.compositions.first() else {
            return Err("Project has no compositions".to_string());
        };
        self.active_comp_id = first.id.clone();
        self.project = Arc::new(project);
        self.selected_layer_id = None;
        self.is_playing = false;
        self.clock = PlaybackClock::from_composition(
            self.project.get_composition(&self.active_comp_id).unwrap(),
        );
        self.project_path = Some(path.to_path_buf());
        self.remember_recent(path);
        self.undo_stack.clear();
        self.redo_stack.clear();
        Ok(())
    }

    /// File stem for window titles and menu labels.
    pub fn project_display_name(&self) -> String {
        if let Some(path) = &self.project_path {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                return stem.to_string();
            }
        }
        self.project.name.clone()
    }

    pub(super) fn remember_recent(&mut self, path: &std::path::Path) {
        self.recent_projects.retain(|p| p != path);
        self.recent_projects.insert(0, path.to_path_buf());
        self.recent_projects.truncate(8);
    }

    /// Clear all remembered recent project paths.
    pub fn clear_recent_projects(&mut self) {
        self.recent_projects.clear();
    }

    /// Toggle play/pause transport state.
    pub fn toggle_playback(&mut self) {
        self.is_playing = !self.is_playing;
        if self.is_playing {
            self.clock.play();
        } else {
            self.clock.pause();
        }
    }

    /// Set the sticky viewport preview resolution (View menu).
    pub fn set_preview_quality(&mut self, quality: PreviewQuality) {
        self.preview_quality = quality;
    }

    /// Effective raster divisor right now: interactive mouse dragging gestures (e.g. gizmo/slider scrub)
    /// use a fast 2x proxy resolution for ultra-responsive manipulation; timeline playback in
    /// Auto drops to half res on non-trivial comps (full quality returns on pause); otherwise
    /// the user's `preview_quality` preference wins (Full = 1, crisp and native).
    pub fn preview_divisor(&self) -> u32 {
        if self.preview_fast {
            2
        } else {
            match self.preview_quality {
                PreviewQuality::Full => 1,
                PreviewQuality::Half => 2,
                PreviewQuality::Quarter => 4,
                PreviewQuality::Auto => {
                    if self.is_playing {
                        let layer_count = self
                            .active_composition()
                            .map(|c| c.layers.len())
                            .unwrap_or(1);
                        if layer_count > 2 {
                            2
                        } else {
                            1
                        }
                    } else {
                        1
                    }
                }
            }
        }
    }

    /// Synchronize the playback clock to the current active composition's
    /// frame rate and duration, preserving the current playback time position.
    pub fn sync_clock_to_active_composition(&mut self) {
        if let Some(comp) = self.active_composition() {
            let pos_seconds = self.clock.position_seconds();
            let was_playing = self.is_playing;
            self.clock = PlaybackClock::from_composition(comp);
            self.clock.seek_seconds(pos_seconds);
            if was_playing {
                self.clock.play();
            }
        }
    }

    /// Seek to continuous `target_time` in seconds, returning true only if the quantized
    /// visual frame changed. Avoids redundant composition re-evaluations during ruler scrubbing.
    pub fn scrub_frame_quantized(&mut self, target_time: f64) -> bool {
        let fps = self
            .active_composition()
            .map(|c| c.frame_rate)
            .unwrap_or(30.0);
        let target_frame = (target_time * fps).round() as i64;
        let prev_frame = self.clock.current_frame();
        self.seek(target_time);
        target_frame != prev_frame
    }

    /// Play transport.
    pub fn play(&mut self) {
        self.is_playing = true;
        self.clock.play();
    }

    /// Pause transport.
    pub fn pause(&mut self) {
        self.is_playing = false;
        self.clock.pause();
    }

    /// Advance the clock by delta time `dt`. Returns true if the visual frame changed.
    pub fn tick(&mut self, dt: Duration) -> bool {
        if !self.is_playing {
            return false;
        }
        let res = self.clock.tick(dt);
        res.frame_changed
    }

    /// Step forward exactly 1 frame.
    pub fn step_forward(&mut self) {
        self.pause();
        self.clock.step_next_frame();
    }

    /// Step backward exactly 1 frame.
    pub fn step_backward(&mut self) {
        self.pause();
        self.clock.step_prev_frame();
    }

    /// Seek to a specific frame number.
    pub fn seek_frame(&mut self, frame: i64) {
        self.clock.seek_frame(frame);
    }

    /// Return the current quantized timecode of the playhead.
    pub fn current_timecode(&self) -> TimeCode {
        self.clock.timecode()
    }

    /// Return the current frame index.
    pub fn current_frame(&self) -> i64 {
        self.clock.current_frame()
    }

    /// Jump transport to beginning of composition.
    pub fn jump_to_start(&mut self) {
        self.pause();
        self.clock.jump_to_comp_start();
    }

    /// Jump transport to end of composition.
    pub fn jump_to_end(&mut self) {
        self.pause();
        self.clock.jump_to_comp_end();
    }

    /// Toggle visibility (eye icon) of a layer.
    pub fn toggle_layer_visibility(&mut self, layer_id: &str) {
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                layer.visible = !layer.visible;
            }
        }
    }

    /// Toggle solo state of a layer.
    pub fn toggle_layer_solo(&mut self, layer_id: &str) {
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                layer.set_solo(!layer.is_solo());
            }
        }
    }

    /// Rename a layer in the active composition.
    pub fn rename_layer(&mut self, layer_id: &str, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        self.checkpoint();
        if let Some(comp) = self.active_composition_mut() {
            if let Some(layer) = comp.get_layer_mut(layer_id) {
                layer.name = name.to_string();
            }
        }
    }

    /// Duplicate a composition (fresh comp id; layer ids remapped,
    /// parent/matte references rewired to the copies).
    pub fn duplicate_composition(&mut self, comp_id: &str) -> Result<String, String> {
        let src = self
            .project
            .get_composition(comp_id)
            .cloned()
            .ok_or_else(|| format!("Composition {comp_id} not found"))?;
        let mut counter = self.project.compositions.len() + 1;
        let mut new_id = format!("comp_{counter}");
        while self.project.get_composition(&new_id).is_some() {
            counter += 1;
            new_id = format!("comp_{counter}");
        }
        let mut copy = src.clone();
        copy.id = new_id.clone();
        copy.name = format!("{} Copy", src.name);
        let mut id_map: HashMap<String, String> = HashMap::new();
        for layer in copy.layers.iter_mut() {
            let fresh = format!("{}_c{counter}", layer.id);
            id_map.insert(layer.id.clone(), fresh.clone());
            layer.id = fresh;
        }
        for layer in copy.layers.iter_mut() {
            if let Some(pid) = &layer.parent_id.clone() {
                layer.parent_id = id_map.get(pid).cloned();
            }
            if let Some(mid) = &layer.matte_layer_id.clone() {
                layer.matte_layer_id = id_map.get(mid).cloned();
            }
        }
        self.checkpoint();
        self.project_mut()
            .add_composition(copy)
            .map_err(|e| format!("{e:?}"))?;
        Ok(new_id)
    }

    /// Pre-compose the given layer: move its source/effects/masks into a
    /// new composition (same canvas size) and replace it in place with a
    /// nested-composition layer keeping transform/opacity/blend.
    pub fn precompose_layer(&mut self, layer_id: &str) -> Result<String, String> {
        let comp = self
            .active_composition()
            .cloned()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer(layer_id)
            .cloned()
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        self.checkpoint();
        let fps = comp.frame_rate;
        let dur_secs =
            (layer.out_point.seconds() - layer.in_point.seconds()).max(1.0 / fps.max(1.0));
        let mut counter = self.project.compositions.len() + 1;
        let mut new_id = format!("comp_pre_{counter}");
        while self.project.get_composition(&new_id).is_some() {
            counter += 1;
            new_id = format!("comp_pre_{counter}");
        }
        let mut inner = layer.clone();
        inner.id = format!("{}_inner", layer.id);
        inner.parent_id = None;
        inner.matte_layer_id = None;
        inner.matte_mode = project::TrackMatteMode::None;
        inner.in_point = TimeCode::from_seconds(0.0, fps);
        inner.out_point = TimeCode::from_seconds(dur_secs, fps);
        inner.start_offset = None;
        // shortcut: parent keeps the real transform/opacity/blend, so the
        // inner layer must be identity or the evaluator applies them twice.
        inner.transform = project::Transform::default();
        inner.opacity = Property::new("Opacity", 100.0);
        inner.blend_mode = project::BlendMode::Normal;
        inner.time_remapping = None;
        inner
            .modifier_graphs
            .retain(|k, _| !k.starts_with("transform.") && k != "opacity");
        inner
            .property_links
            .retain(|k, _| !k.starts_with("transform.") && k != "opacity");
        let mut new_comp = Composition::new(
            &new_id,
            &layer.name,
            comp.width,
            comp.height,
            fps,
            TimeCode::from_seconds(dur_secs, fps),
        );
        new_comp.add_layer(inner).map_err(|e| format!("{e:?}"))?;
        self.project_mut()
            .add_composition(new_comp)
            .map_err(|e| format!("{e:?}"))?;
        let parent_comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let parent = parent_comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| "Layer vanished".to_string())?;
        parent.source = LayerSource::NestedComposition {
            composition_id: new_id.clone(),
        };
        // Inner comp starts at 0, so no offset: (t - in_point) is already
        // inner-local time; adding in_point again skipped early frames.
        parent.start_offset = None;
        parent
            .modifier_graphs
            .retain(|k, _| k.starts_with("transform.") || k == "opacity");
        parent
            .property_links
            .retain(|k, _| k.starts_with("transform.") || k == "opacity");
        parent.time_remapping = None;
        parent.effects.clear();
        parent.masks.clear();
        Ok(new_id)
    }

    /// Toggle time remapping on a layer (the evaluator applies it for
    /// nested compositions). Enabling seeds an identity remap.
    /// Returns the new enabled state.
    pub fn toggle_time_remapping(&mut self, layer_id: &str) -> bool {
        self.checkpoint();
        let Some(comp) = self.active_composition_mut() else {
            return false;
        };
        let Some(layer) = comp.get_layer_mut(layer_id) else {
            return false;
        };
        if layer.time_remapping.is_some() {
            layer.time_remapping = None;
            return false;
        }
        let start = layer.start_offset.map(|tc| tc.seconds()).unwrap_or(0.0);
        let dur = (layer.out_point.seconds() - layer.in_point.seconds()).max(0.0);
        let mut prop = Property::new("Time Remapping", start);
        prop.keyframes.push(Keyframe::new(layer.in_point, start));
        prop.keyframes
            .push(Keyframe::new(layer.out_point, start + dur));
        layer.time_remapping = Some(prop);
        true
    }

    /// Freeze the layer at the current playhead frame (constant time
    /// remapping; effective for nested compositions).
    pub fn freeze_frame_at_playhead(&mut self, layer_id: &str) -> Result<(), String> {
        self.checkpoint();
        let playhead = self.clock.timecode().seconds();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        let in_s = layer.in_point.seconds();
        let out_s = layer.out_point.seconds();
        let start_off = layer.start_offset.map(|tc| tc.seconds()).unwrap_or(0.0);
        let local = (playhead - in_s + start_off).clamp(0.0, (out_s - in_s).max(0.0));
        let mut prop = Property::new("Time Remapping", local);
        prop.keyframes = vec![
            Keyframe::new(layer.in_point, local),
            Keyframe::new(layer.out_point, local),
        ];
        layer.time_remapping = Some(prop);
        Ok(())
    }

    /// Add a new colored solid layer into the active composition.
    /// Create a new composition with user-chosen settings (After Effects-style
    /// "New Composition" dialog) and make it active. The name is auto-derived
    /// (`Composition N`) when `name` is empty.
    pub fn add_composition(
        &mut self,
        name: &str,
        width: u32,
        height: u32,
        frame_rate: f64,
        duration_secs: f64,
        background: Color,
    ) -> Result<String, String> {
        self.checkpoint();
        let mut counter = self.project.compositions.len() + 1;
        let mut id = format!("comp_{counter}");
        while self.project.get_composition(&id).is_some() {
            counter += 1;
            id = format!("comp_{counter}");
        }
        let fps = if frame_rate > 0.0 { frame_rate } else { 30.0 };
        let comp_name = if name.trim().is_empty() {
            format!("Composition {counter}")
        } else {
            name.trim().to_string()
        };
        let mut comp = Composition::new(
            &id,
            comp_name,
            width.max(1),
            height.max(1),
            fps,
            TimeCode::from_seconds(duration_secs.max(1.0), fps),
        );
        comp.background_color = background;
        self.project_mut()
            .add_composition(comp)
            .map_err(|e| format!("Failed to add composition: {e:?}"))?;
        self.active_comp_id = id.clone();
        self.selected_layer_id = None;
        self.sync_clock_to_active_composition();
        Ok(id)
    }

    pub fn add_solid_layer(
        &mut self,
        name: &str,
        color: Color,
        width: u32,
        height: u32,
    ) -> Result<String, String> {
        self.checkpoint();
        let (id, in_pt, out_pt, comp_w, comp_h) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let mut counter = comp.layers.len() + 1;
            let mut id = format!("layer_solid_{counter}");
            while comp.get_layer(&id).is_some() {
                counter += 1;
                id = format!("layer_solid_{counter}");
            }
            (
                id,
                TimeCode::zero(comp.frame_rate),
                comp.duration,
                comp.width,
                comp.height,
            )
        };

        let effective_w = if width == 0 { comp_w } else { width };
        let effective_h = if height == 0 { comp_h } else { height };

        let mut layer = Layer::solid(&id, name, color, effective_w, effective_h, in_pt, out_pt);
        layer.transform.position.set_value(Vec2::ZERO);
        layer.transform.anchor_point.set_value(Vec2::new(
            (effective_w / 2) as f32,
            (effective_h / 2) as f32,
        ));

        let comp_mut = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        comp_mut
            .insert_layer(0, layer)
            .map_err(|e| format!("Failed to add layer: {e:?}"))?;

        self.selected_layer_id = Some(id.clone());
        Ok(id)
    }

    /// Add a new Adjustment layer to the active composition.
    pub fn add_adjustment_layer(&mut self, name: Option<&str>) -> Result<String, String> {
        self.checkpoint();
        let (id, in_pt, out_pt, comp_w, comp_h) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let mut counter = comp.layers.len() + 1;
            let mut id = format!("layer_adjustment_{counter}");
            while comp.get_layer(&id).is_some() {
                counter += 1;
                id = format!("layer_adjustment_{counter}");
            }
            (
                id,
                TimeCode::zero(comp.frame_rate),
                comp.duration,
                comp.width,
                comp.height,
            )
        };

        let layer_name = name.unwrap_or("Adjustment Layer 1");
        let mut layer = Layer::adjustment(&id, layer_name, in_pt, out_pt);
        layer.transform.position.set_value(Vec2::ZERO);
        layer
            .transform
            .anchor_point
            .set_value(Vec2::new((comp_w / 2) as f32, (comp_h / 2) as f32));

        let comp_mut = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        comp_mut
            .insert_layer(0, layer)
            .map_err(|e| format!("Failed to add adjustment layer: {e:?}"))?;

        self.selected_layer_id = Some(id.clone());
        Ok(id)
    }

    /// Add a Null control layer (no pixels — parenting + linkable values).
    pub fn add_null_layer(&mut self, name: Option<&str>) -> Result<String, String> {
        self.checkpoint();
        let (id, in_pt, out_pt) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let mut counter = comp.layers.len() + 1;
            let mut id = format!("layer_null_{counter}");
            while comp.get_layer(&id).is_some() {
                counter += 1;
                id = format!("layer_null_{counter}");
            }
            (id, TimeCode::zero(comp.frame_rate), comp.duration)
        };

        let layer_name = name.unwrap_or("Null 1");
        let mut layer = Layer::null(&id, layer_name, in_pt, out_pt);
        // Zero/zero: the null point sits exactly at the comp center (world
        // origin), and rotation pivots around the point itself.
        layer.transform.position.set_value(Vec2::ZERO);
        layer.transform.anchor_point.set_value(Vec2::ZERO);

        let comp_mut = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        comp_mut
            .insert_layer(0, layer)
            .map_err(|e| format!("Failed to add null layer: {e:?}"))?;

        self.selected_layer_id = Some(id.clone());
        Ok(id)
    }

    /// Switch a null layer's viewport gizmo shape.
    pub fn set_null_gizmo(
        &mut self,
        layer_id: &str,
        gizmo: project::NullGizmo,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| "No such layer".to_string())?;
        if let LayerSource::Null { gizmo: g, .. } = &mut layer.source {
            *g = gizmo;
            Ok(())
        } else {
            Err("Not a null layer".to_string())
        }
    }

    /// Set a null layer's viewport gizmo tint (purely visual).
    pub fn set_null_gizmo_color(&mut self, layer_id: &str, color: Color) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| "No such layer".to_string())?;
        if let LayerSource::Null { color: c, .. } = &mut layer.source {
            *c = color;
            Ok(())
        } else {
            Err("Not a null layer".to_string())
        }
    }

    /// Import a media file from disk (image or video), register it in project assets,
    /// and add a new centered layer to the active composition.
    pub fn import_media_file(&mut self, path: PathBuf) -> Result<String, String> {
        self.checkpoint();
        let (_comp_w, _comp_h, frame_rate, duration) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            (comp.width, comp.height, comp.frame_rate, comp.duration)
        };

        // Dimensions must match the decoded content box (native image px;
        // for video the ffmpeg-scaled frame dims) so the spawn anchor lands
        // on the true content center (1920x1080 only as last resort).
        let (width, height) = match image::image_dimensions(&path) {
            Ok((w, h)) => (w, h),
            Err(_) => crate::video::probe_video(&path)
                .map(|v| crate::video::scaled_video_dims(&v))
                .unwrap_or((1920, 1080)),
        };

        let file_stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Media")
            .to_string();

        let asset_id = {
            let mut counter = self.project.assets.len() + 1;
            let mut id = format!("asset_media_{counter}");
            while self.project.assets.iter().any(|a| a.id == id) {
                counter += 1;
                id = format!("asset_media_{counter}");
            }
            id
        };

        let asset = Asset::from_path(&asset_id, &file_stem, &path);
        let is_image = asset.is_image();
        let is_audio = asset.is_audio();
        let is_video = asset.is_video();
        self.project_mut().assets.push(asset);

        let layer_id = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let mut counter = comp.layers.len() + 1;
            let mut id = format!("layer_media_{counter}");
            while comp.get_layer(&id).is_some() {
                counter += 1;
                id = format!("layer_media_{counter}");
            }
            id
        };

        let in_pt = TimeCode::zero(frame_rate);
        let out_pt = duration;
        let audio_out = crate::audio::probe_audio(&path)
            .map(|a| a.duration)
            .filter(|d| *d > 0.0)
            .map(|d| TimeCode::from_seconds(d, frame_rate))
            .map_or(out_pt, |t| {
                if t.frames() > out_pt.frames() {
                    out_pt
                } else {
                    t
                }
            });

        let mut layers: Vec<Layer> = Vec::new();
        if is_audio {
            layers.push(Layer::audio(
                &layer_id, &file_stem, &asset_id, in_pt, audio_out,
            ));
        } else {
            let mut layer = if is_image {
                Layer::image_with_dimensions(
                    &layer_id, &file_stem, &asset_id, width, height, in_pt, out_pt,
                )
            } else {
                Layer::video(&layer_id, &file_stem, &asset_id, in_pt, in_pt, out_pt)
            };
            layer.transform.position.set_value(Vec2::ZERO);
            layer
                .transform
                .anchor_point
                .set_value(Vec2::new((width / 2) as f32, (height / 2) as f32));
            layers.push(layer);
            // A video carrying an audio stream brings its audio track in too.
            if is_video && crate::audio::probe_audio(&path).is_some_and(|a| a.has_stream) {
                layers.push(Layer::audio(
                    format!("{layer_id}_audio"),
                    format!("{file_stem} (Audio)"),
                    &asset_id,
                    in_pt,
                    audio_out,
                ));
            }
        }

        let comp_mut = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        for (i, layer) in layers.into_iter().enumerate() {
            comp_mut
                .insert_layer(i, layer)
                .map_err(|e| format!("Failed to add media layer: {e:?}"))?;
        }

        self.selected_layer_id = Some(layer_id.clone());
        Ok(layer_id)
    }

    /// Import multiple media files at once, registering them in project assets
    /// and adding them to the active composition.
    pub fn import_multiple_media_files(&mut self, paths: &[PathBuf]) -> Result<usize, String> {
        if paths.is_empty() {
            return Ok(0);
        }
        self.checkpoint();
        let mut count = 0;
        for path in paths {
            if self.import_media_file(path.clone()).is_ok() {
                count += 1;
            }
        }
        Ok(count)
    }

    /// Import all supported media files in a directory.
    pub fn import_media_folder(&mut self, folder: &StdPath) -> Result<usize, String> {
        let entries = std::fs::read_dir(folder).map_err(|e| e.to_string())?;
        let supported = [
            "png", "jpg", "jpeg", "mp4", "mov", "webm", "wav", "mp3", "ogg",
        ];
        let mut paths = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                    if supported.iter().any(|&s| s.eq_ignore_ascii_case(ext)) {
                        paths.push(path);
                    }
                }
            }
        }
        paths.sort();
        self.import_multiple_media_files(&paths)
    }

    /// Rasterize one frame of `cid` out of a `Project` into raw RGBA8 bytes at
    /// the requested output size.
    ///
    /// This is the per-frame render callback the export crate drives. It is a
    /// free-standing function taking only a `Project`, so it runs on a worker
    /// thread with no `EditorState`, runtime, or window involved.
    pub fn render_export_frame(
        proj: &Project,
        cid: &str,
        fr: i64,
        w: u32,
        h: u32,
    ) -> Result<Vec<u8>, String> {
        let comp = proj
            .get_composition(cid)
            .ok_or_else(|| "missing".to_string())?;
        let fps = if comp.frame_rate > 0.0 {
            comp.frame_rate
        } else {
            30.0
        };
        let time = TimeCode::from_frames(fr, fps);
        let graph = SceneGraph::from_project(proj, cid).map_err(|e| format!("{e:?}"))?;
        let evaluator = LayerStackEvaluator::new();
        let stack = evaluator
            .evaluate_with_project(&graph, proj, &time)
            .map_err(|e| format!("{e:?}"))?;
        let mut assets = std::collections::HashMap::new();
        // Decode the video frame each video layer needs at this timecode so
        // exports match the preview (ffprobe/ffmpeg are the same machine-local
        // tools the preview path uses; unprobeable files stay a slate).
        for layer in &stack.evaluated_layers {
            if let LayerSource::Video { asset_id, .. } = &layer.source {
                let Some(asset) = proj.get_asset(asset_id) else {
                    continue;
                };
                let path = asset.path.clone();
                let Some(info) = crate::video::probe_video(&path) else {
                    continue;
                };
                let secs = layer.time_offset_seconds.max(0.0);
                let vframe = (secs * info.fps.max(1e-3) as f64).floor() as i64;
                let vframe = if info.frames > 0 {
                    vframe.clamp(0, info.frames - 1)
                } else {
                    vframe.max(0)
                };
                if let Some(img) = crate::video::decode_video_frame_at(&path, vframe, &info) {
                    assets.insert(asset_id.clone(), std::sync::Arc::new(img));
                }
            }
        }
        let buffer = crate::raster::comp::rasterize_comp(crate::raster::comp::RasterizeCompArgs {
            stack: &stack,
            comp_w: comp.width as f32,
            comp_h: comp.height as f32,
            bg: comp.background_color,
            out_w: w,
            out_h: h,
            time_s: fr as f32 / (fps as f32).max(1.0),
            frame: fr,
            playing: false,
            duration_s: comp.duration.seconds() as f32,
            assets: &mut assets,
        });
        Ok(buffer.to_rgba8())
    }

    /// Export the current frame of the active composition as a PNG image to the given path.
    pub fn export_frame_as_png(&self, path: &StdPath) -> Result<(), String> {
        let comp = self
            .active_composition()
            .ok_or_else(|| "No active composition to export".to_string())?;
        let comp_w = comp.width;
        let comp_h = comp.height;
        let stack = self
            .evaluate_current_frame()
            .map_err(|e| format!("Failed to evaluate frame: {e}"))?;
        let mut assets = std::collections::HashMap::new();
        let current_frame = self.clock.current_frame();
        let fps = comp.frame_rate.max(1.0) as f32;
        let time_s = current_frame as f32 / fps;
        let duration_s = comp.duration.seconds() as f32;

        let buf = crate::raster::comp::rasterize_comp(crate::raster::comp::RasterizeCompArgs {
            stack: &stack,
            comp_w: comp_w as f32,
            comp_h: comp_h as f32,
            bg: comp.background_color,
            out_w: comp_w,
            out_h: comp_h,
            time_s,
            frame: current_frame,
            playing: false,
            duration_s,
            assets: &mut assets,
        });

        let rgba_bytes = buf.to_rgba8();
        let img = image::RgbaImage::from_raw(comp_w, comp_h, rgba_bytes)
            .ok_or_else(|| "Failed to construct RGBA image from buffer".to_string())?;
        img.save(path)
            .map_err(|e| format!("Failed to save PNG: {e}"))?;
        Ok(())
    }

    /// Add an existing asset from the project into the active composition as a layer.
    pub fn add_asset_layer(&mut self, asset_id: &str) -> Result<String, String> {
        self.checkpoint();
        let (_comp_w, _comp_h, frame_rate, duration) = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            (comp.width, comp.height, comp.frame_rate, comp.duration)
        };

        let asset = self
            .project
            .get_asset(asset_id)
            .cloned()
            .ok_or_else(|| format!("Asset {asset_id} not found"))?;

        let is_image = asset.is_image();
        let is_audio = asset.is_audio();
        let is_video = asset.is_video();
        let name = asset.name.clone();
        let asset_path = std::path::PathBuf::from(&asset.path);

        let (width, height) = match image::image_dimensions(&asset_path) {
            Ok((w, h)) => (w, h),
            Err(_) => crate::video::probe_video(&asset_path)
                .map(|v| crate::video::scaled_video_dims(&v))
                .unwrap_or((1920, 1080)),
        };

        let layer_id = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let mut counter = comp.layers.len() + 1;
            let mut id = format!("layer_asset_{counter}");
            while comp.get_layer(&id).is_some() {
                counter += 1;
                id = format!("layer_asset_{counter}");
            }
            id
        };

        let in_pt = TimeCode::zero(frame_rate);
        let out_pt = duration;
        let audio_out = crate::audio::probe_audio(&asset_path)
            .map(|a| a.duration)
            .filter(|d| *d > 0.0)
            .map(|d| TimeCode::from_seconds(d, frame_rate))
            .map_or(out_pt, |t| {
                if t.frames() > out_pt.frames() {
                    out_pt
                } else {
                    t
                }
            });

        let mut layers: Vec<Layer> = Vec::new();
        if is_audio {
            layers.push(Layer::audio(&layer_id, &name, asset_id, in_pt, audio_out));
        } else {
            let mut layer = if is_image {
                Layer::image_with_dimensions(
                    &layer_id, &name, asset_id, width, height, in_pt, out_pt,
                )
            } else {
                Layer::video(&layer_id, &name, asset_id, in_pt, in_pt, out_pt)
            };
            layer.transform.position.set_value(Vec2::ZERO);
            layer
                .transform
                .anchor_point
                .set_value(Vec2::new((width / 2) as f32, (height / 2) as f32));
            layers.push(layer);
            if is_video && crate::audio::probe_audio(&asset_path).is_some_and(|a| a.has_stream) {
                layers.push(Layer::audio(
                    format!("{layer_id}_audio"),
                    format!("{name} (Audio)"),
                    asset_id,
                    in_pt,
                    audio_out,
                ));
            }
        }

        let comp_mut = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        for (i, layer) in layers.into_iter().enumerate() {
            comp_mut
                .insert_layer(i, layer)
                .map_err(|e| format!("Failed to add asset layer: {e:?}"))?;
        }

        self.selected_layer_id = Some(layer_id.clone());
        Ok(layer_id)
    }

    /// Import a generated sample image (400x400 PNG gradient) for immediate testing.
    pub fn import_sample_image(&mut self) -> Result<String, String> {
        let sample_path = std::env::temp_dir().join("motion_studio_sample_gradient.png");
        let mut imgbuf = image::ImageBuffer::new(400, 400);
        for (x, y, pixel) in imgbuf.enumerate_pixels_mut() {
            let r = (x as f32 / 400.0 * 255.0) as u8;
            let g = (y as f32 / 400.0 * 255.0) as u8;
            let b = 220u8;
            *pixel = image::Rgba([r, g, b, 255]);
        }
        imgbuf
            .save(&sample_path)
            .map_err(|e| format!("Failed to create sample image: {e}"))?;
        self.import_media_file(sample_path)
    }

    /// Import a generated sample video placeholder for immediate testing.
    pub fn import_sample_video(&mut self) -> Result<String, String> {
        let sample_path = std::env::temp_dir().join("motion_studio_sample_footage.mp4");
        if !sample_path.exists() {
            let _ = std::fs::write(&sample_path, b"DEMO_MP4_VIDEO_FOOTAGE");
        }
        self.import_media_file(sample_path)
    }

    /// Pre-defined GLSL shader presets that users can immediately apply and learn from.
    pub const GLSL_PRESETS: &'static [(&'static str, &'static str)] = &[
        ("Default Boost", project::Effect::default_glsl_code()),
        (
            "Color Wave",
            "// Color Wave Shader\nvoid mainImage(out vec4 fragColor, in vec2 uv, in vec4 inColor) {\n    float wave = sin(uv.x * param3 * 10.0 + param1 * 3.0) * 0.5 + 0.5;\n    vec3 col = mix(inColor.rgb, vec3(wave, 1.0 - wave, 0.8), param2 / 100.0);\n    fragColor = vec4(col, inColor.a * (param4 / 100.0));\n}",
        ),
        (
            "Glow Shimmer",
            "// Glow Shimmer Shader\nvoid mainImage(out vec4 fragColor, in vec2 uv, in vec4 inColor) {\n    float glow = 1.0 + (param2 / 50.0) * sin(param1 * 4.0);\n    fragColor = vec4(clamp(inColor.rgb * glow, 0.0, 1.0), inColor.a);\n}",
        ),
        (
            "CRT Scanlines",
            "// CRT Scanlines Shader\nvoid mainImage(out vec4 fragColor, in vec2 uv, in vec4 inColor) {\n    float line = sin(uv.y * param3 * 100.0) * 0.5 + 0.5;\n    vec3 col = inColor.rgb * (1.0 - (param2 / 100.0) * (1.0 - line));\n    fragColor = vec4(col, inColor.a);\n}",
        ),
    ];

    /// Delete the currently selected layer from the active composition.
    pub fn delete_selected_layer(&mut self) -> Result<String, String> {
        self.checkpoint();
        let sel_id = self
            .selected_layer_id
            .take()
            .ok_or_else(|| "No layer selected to delete".to_string())?;

        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;

        comp.remove_layer(&sel_id)
            .ok_or_else(|| format!("Layer {sel_id} not found in composition"))?;

        // Automatically select the nearest remaining layer if any
        self.selected_layer_id = comp.layers.last().map(|l| l.id.clone());
        Ok(sel_id)
    }

    /// Remove a layer by its ID.
    pub fn remove_layer_by_id(&mut self, layer_id: &str) -> Result<(), String> {
        self.checkpoint();
        let is_selected = self.selected_layer_id.as_deref() == Some(layer_id);
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;

        comp.remove_layer(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found in composition"))?;

        if is_selected {
            self.selected_layer_id = comp.layers.last().map(|l| l.id.clone());
        }
        Ok(())
    }

    /// Move the currently selected layer up in the stack (toward index 0, on top visually).
    pub fn move_selected_layer_up(&mut self) -> Result<(), String> {
        self.checkpoint();
        let sel_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;
        self.move_layer_up(&sel_id)
    }

    /// Move the currently selected layer down in the stack (away from index 0, lower visually).
    pub fn move_selected_layer_down(&mut self) -> Result<(), String> {
        self.checkpoint();
        let sel_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;
        self.move_layer_down(&sel_id)
    }

    /// Move a layer identified by ID up in the visual stack.
    pub fn move_layer_up(&mut self, layer_id: &str) -> Result<(), String> {
        let current_idx = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            comp.layer_index(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?
        };
        if current_idx == 0 {
            return Ok(());
        }
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        comp.move_layer(current_idx, current_idx - 1)
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    }

    /// Move a layer identified by ID down in the visual stack.
    pub fn move_layer_down(&mut self, layer_id: &str) -> Result<(), String> {
        let current_idx = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            comp.layer_index(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?
        };
        let len = self
            .active_composition()
            .map(|c| c.layers.len())
            .unwrap_or(0);
        if current_idx + 1 >= len {
            return Ok(());
        }
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        comp.move_layer(current_idx, current_idx + 1)
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    }

    /// Reorder a layer directly to a specific target index.
    pub fn reorder_layer(&mut self, layer_id: &str, new_index: usize) -> Result<(), String> {
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;

        comp.reorder_layer(layer_id, new_index)
            .map_err(|e| format!("{e:?}"))
    }

    /// Drag-and-drop reorder: move a layer to the hovered row's slot (one
    /// undo step). No-op when the target equals the current index.
    pub fn move_layer_to(&mut self, layer_id: &str, index: usize) -> Result<(), String> {
        let current = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            comp.layer_index(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?
        };
        if current == index {
            return Ok(());
        }
        self.checkpoint();
        self.reorder_layer(layer_id, index)
    }

    /// Delete an asset from project by its asset ID.
    pub fn delete_asset(&mut self, asset_id: &str) -> Result<(), String> {
        let idx = self
            .project
            .assets
            .iter()
            .position(|a| a.id == asset_id)
            .ok_or_else(|| format!("Asset {asset_id} not found"))?;
        self.checkpoint();
        self.project_mut().assets.remove(idx);
        Ok(())
    }

    /// Update custom GLSL / WGSL shader code on an effect.
    pub fn update_glsl_code(&mut self, effect_id: &str, code: &str) -> Result<(), String> {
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
            .ok_or_else(|| format!("Effect {effect_id} not found"))?;

        if effect.set_glsl_code(code) {
            Ok(())
        } else {
            Err(format!("Effect {effect_id} is not a GLSL shader effect"))
        }
    }

    /// Add an effect of `effect_type` to the currently selected layer.
    pub fn add_effect_to_selected_layer(
        &mut self,
        effect_type: EffectType,
    ) -> Result<String, String> {
        self.add_effect_to_selected_layer_named(effect_type, None)
    }

    /// Apply an installed effect package to the selected layer. The package
    /// source is embedded in the project, so removing the package later keeps
    /// this effect working.
    pub fn add_installed_effect_to_selected_layer(
        &mut self,
        name: &str,
        source: &str,
    ) -> Result<String, String> {
        self.add_effect_to_selected_layer_named(
            EffectType::shader_lab(source),
            Some(name.to_string()),
        )
    }

    pub(super) fn add_effect_to_selected_layer_named(
        &mut self,
        effect_type: EffectType,
        name: Option<String>,
    ) -> Result<String, String> {
        self.checkpoint();
        let display_name = name.unwrap_or_else(|| effect_type.type_name().to_string());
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

        let slug = display_name.to_lowercase().replace([' ', '&'], "_");
        let fx_id = format!("fx_{slug}_{}", layer.effects.len() + 1);

        let effect = Effect::new(&fx_id, display_name, effect_type);
        let id = layer.add_effect(effect);
        Ok(id)
    }

    /// Re-read the plug-in registry + effects folder after an external change.
    pub(super) fn refresh_plugins(&mut self) {
        let (installed_effects, ofx_bundles) = load_plugin_state();
        self.installed_effects = installed_effects;
        self.ofx_bundles = ofx_bundles;
        self.plugins_rev = self.plugins_rev.wrapping_add(1);
    }

    pub(super) fn plugin_registry(&self) -> project::plugin::PluginRegistry {
        plugin_registry_file()
            .map(|p| project::plugin::load_registry(&p))
            .unwrap_or_default()
    }

    pub(super) fn save_plugin_registry(
        &self,
        registry: &project::plugin::PluginRegistry,
    ) -> Result<(), String> {
        let path =
            plugin_registry_file().ok_or_else(|| "No config directory available".to_string())?;
        project::plugin::save_registry(&path, registry)
    }

    /// Install (or reinstall) an effect package file. The shader is compiled
    /// first, so a broken package is rejected instead of listed.
    pub fn install_effect_package(&mut self, path: &StdPath) -> Result<String, String> {
        let dir = effects_dir().ok_or_else(|| "No config directory available".to_string())?;
        let source =
            std::fs::read_to_string(path).map_err(|e| format!("Read effect failed: {e}"))?;
        renderer::shader_lab::compile_source(&source).map_err(|e| format!("Shader error: {e}"))?;
        let installed = project::plugin::install_effect_source(&source, &dir)?;
        let mut registry = self.plugin_registry();
        registry.disabled_effects.remove(&installed.file);
        self.save_plugin_registry(&registry)?;
        self.refresh_plugins();
        Ok(installed.name)
    }

    /// Enable or disable an installed effect (disabled effects are hidden
    /// from the Effects browser but keep working in saved projects).
    pub fn set_installed_effect_enabled(
        &mut self,
        file: &str,
        enabled: bool,
    ) -> Result<(), String> {
        let mut registry = self.plugin_registry();
        if enabled {
            registry.disabled_effects.remove(file);
        } else {
            registry.disabled_effects.insert(file.to_string());
        }
        self.save_plugin_registry(&registry)?;
        self.refresh_plugins();
        Ok(())
    }

    /// Delete an installed effect package from the config folder.
    pub fn remove_installed_effect(&mut self, file: &str) -> Result<(), String> {
        let dir = effects_dir().ok_or_else(|| "No config directory available".to_string())?;
        project::plugin::remove_effect_file(&dir, file)?;
        let mut registry = self.plugin_registry();
        registry.disabled_effects.remove(file);
        self.save_plugin_registry(&registry)?;
        self.refresh_plugins();
        Ok(())
    }

    /// Register every `.ofx` bundle under `root`. Metadata only — the host
    /// cannot execute third-party OFX binaries yet.
    pub fn scan_ofx_folder(&mut self, root: &StdPath) -> Result<usize, String> {
        let found = project::plugin::find_ofx_bundles(root);
        if found.is_empty() {
            return Err("No .ofx bundles found in that folder".to_string());
        }
        let mut registry = self.plugin_registry();
        for bundle in found {
            match registry
                .ofx_bundles
                .iter_mut()
                .find(|b| b.path.eq_ignore_ascii_case(&bundle.path))
            {
                Some(existing) => *existing = bundle,
                None => registry.ofx_bundles.push(bundle),
            }
        }
        registry.ofx_bundles.sort_by_key(|b| b.name.to_lowercase());
        self.save_plugin_registry(&registry)?;
        self.refresh_plugins();
        Ok(self.ofx_bundles.len())
    }

    /// Forget a registered OpenFX bundle (does not touch its files).
    pub fn remove_ofx_bundle(&mut self, path: &str) -> Result<(), String> {
        let mut registry = self.plugin_registry();
        registry
            .ofx_bundles
            .retain(|b| !b.path.eq_ignore_ascii_case(path));
        self.save_plugin_registry(&registry)?;
        self.refresh_plugins();
        Ok(())
    }

    /// Set a Match Color / Match Light effect's reference layer.
    pub fn set_match_reference(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        reference_layer_id: &str,
    ) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| "No such layer".to_string())?;
        let fx = layer
            .get_effect_mut(effect_id)
            .ok_or_else(|| "No such effect".to_string())?;
        match &mut fx.effect_type {
            EffectType::MatchColor {
                reference_layer, ..
            }
            | EffectType::MatchLight {
                reference_layer, ..
            } => {
                *reference_layer = reference_layer_id.to_string();
                Ok(())
            }
            _ => Err("Not a match effect".to_string()),
        }
    }

    /// Remove an effect by ID from a specific layer.
    pub fn remove_layer_effect(&mut self, layer_id: &str, effect_id: &str) -> Result<(), String> {
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;

        layer
            .remove_effect(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        Ok(())
    }

    /// Remove an effect by ID from the currently selected layer.
    pub fn remove_effect_from_selected_layer(&mut self, effect_id: &str) -> Result<(), String> {
        self.checkpoint();
        let selected_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;
        self.remove_layer_effect(&selected_id, effect_id)
    }

    /// Drag-and-drop reorder: move an effect to the hovered card's slot
    /// (one undo step). No-op when the target equals the current index.
    pub fn move_effect_to(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        index: usize,
    ) -> Result<(), String> {
        let current = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(layer_id)
                .ok_or_else(|| format!("Layer {layer_id} not found"))?;
            layer
                .effects
                .iter()
                .position(|e| e.id == effect_id)
                .ok_or_else(|| format!("Effect {effect_id} not found"))?
        };
        if current == index {
            return Ok(());
        }
        self.checkpoint();
        let comp = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer_mut(layer_id)
            .ok_or_else(|| format!("Layer {layer_id} not found"))?;
        layer.move_effect(current, index.min(layer.effects.len().saturating_sub(1)));
        Ok(())
    }

    /// Toggle enabled state of an effect on a specific layer.
    pub fn toggle_layer_effect_enabled(
        &mut self,
        layer_id: &str,
        effect_id: &str,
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
        effect.toggle_enabled();
        Ok(())
    }

    /// Toggle enabled state of an effect on the currently selected layer.
    pub fn toggle_effect_enabled(&mut self, effect_id: &str) -> Result<(), String> {
        self.checkpoint();
        let selected_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;
        self.toggle_layer_effect_enabled(&selected_id, effect_id)
    }
}
