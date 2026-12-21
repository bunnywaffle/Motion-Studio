// Split from state.rs (Phase 3): EditorState impl part.
use super::*;

impl EditorState {
    /// Return all installed system fonts across Windows, macOS, and Linux.
    pub fn available_system_fonts() -> &'static [String] {
        available_system_fonts()
    }

    /// Return the machine-appropriate default font family for new text layers.
    pub fn default_font_family() -> String {
        default_font_family()
    }

    /// Resolve a requested font family against installed system fonts,
    /// falling back to the machine default when it is not installed.
    pub fn resolve_font_family(requested: &str) -> String {
        resolve_font_family(requested)
    }

    /// Create a new EditorState pre-seeded with a starter composition and animated demo layers.
    pub fn new() -> Self {
        let mut state = Self::blank();
        state.seed_demo_layers();
        state
    }

    /// Create a completely blank EditorState with a clean composition and no layers.
    pub fn blank() -> Self {
        let mut project = Project::new("proj_default", "Motion Studio Project");
        let comp = Composition::hd_1080p_30fps("comp_main", "Untitled Composition", 5.0);
        let clock = PlaybackClock::from_composition(&comp);
        let active_comp_id = "comp_main".to_string();
        let selected_layer_id = None;
        project.add_composition(comp).unwrap();
        let (installed_effects, ofx_bundles) = load_plugin_state();

        Self {
            project: Arc::new(project),
            active_comp_id,
            clock,
            selected_layer_id,
            is_playing: false,
            active_tool: EditorTool::Move,
            last_shape_tool: EditorTool::ShapeRect,
            tool_flyout: false,
            timeline_full_width: false,
            snapping: true,
            value_edit_key: None,
            value_editor: None,
            value_editor_sub: None,
            evaluator: LayerStackEvaluator::new(),
            tool_font_size: 48.0,
            tool_text_color: Color::WHITE,
            tool_shape_fill: Color::from_rgba_u8(168, 85, 247, 255),
            tool_solid_color: Color::from_rgba_u8(59, 130, 246, 255),
            tool_path_mode: PathDrawMode::Both,
            tool_path_width: 2.0,
            tool_rotate_step: 15.0,
            preview_fast: false,
            suppress_checkpoint: false,
            preview_quality: PreviewQuality::Auto,
            project_path: None,
            recent_projects: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            spline_editor_open: false,
            spline_prop_path: "transform.position".to_string(),
            active_mask_edit: None,
            last_m_press_time: None,
            timeline_masks_reveal_all: false,
            timeline_masks_reveal_path: false,
            copied_property_link: None,
            property_link_toast: None,
            layer_clipboard: None,
            asset_clipboard: None,
            user_animation_presets: load_user_animation_presets(),
            installed_effects,
            ofx_bundles,
            plugins_rev: 0,
            dock_area: None,
            graph_view: None,
        }
    }

    /// Apply persisted app settings (editing/viewport/tool defaults) to the state.
    pub fn apply_settings(&mut self, settings: &AppSettings) {
        self.snapping = settings.snapping;
        self.timeline_full_width = settings.timeline_full_width;
        self.preview_quality = settings.quality();
        self.tool_font_size = settings.tool_font_size.max(1.0);
        self.tool_rotate_step = settings.tool_rotate_step.max(0.1);
        self.tool_path_width = settings.tool_path_width.max(0.1);
        self.tool_path_mode = settings.path_mode();
    }

    /// Seed the active composition with the three animated demo layers used in tests
    /// (Background Solid, Animated Box, Accent Badge). Clears any existing layers first.
    /// Selects "layer_accent" as the active layer after seeding.
    pub fn seed_demo_layers(&mut self) {
        let fps = 30.0;
        let tc0 = TimeCode::from_frames(0, fps);
        let tc150 = TimeCode::from_frames(150, fps);

        let mut bg_solid = Layer::solid(
            "layer_bg",
            "Background Solid",
            Color::from_hex("#121316").unwrap_or(Color::BLACK),
            1920,
            1080,
            tc0,
            tc150,
        );
        bg_solid.transform.position.set_value(Vec2::ZERO);
        bg_solid
            .transform
            .anchor_point
            .set_value(Vec2::new(960.0, 540.0));

        let mut accent = Layer::solid(
            "layer_accent",
            "Animated Box",
            Color::from_hex("#3B82F6").unwrap_or(Color::BLUE),
            300,
            300,
            tc0,
            tc150,
        );
        accent
            .transform
            .anchor_point
            .set_value(Vec2::new(150.0, 150.0));
        accent.transform.position.set_value(Vec2::ZERO);
        accent.transform.position.add_keyframe(Keyframe::bezier(
            TimeCode::from_frames(0, fps),
            Vec2::new(-200.0, 0.0),
            None,
            Some(KeyframeTangent::ease_in_out_out()),
        ));
        accent.transform.position.add_keyframe(Keyframe::bezier(
            TimeCode::from_frames(60, fps),
            Vec2::new(200.0, 0.0),
            Some(KeyframeTangent::ease_in_out_in()),
            Some(KeyframeTangent::ease_in_out_out()),
        ));
        accent.transform.position.add_keyframe(Keyframe::bezier(
            TimeCode::from_frames(120, fps),
            Vec2::new(-200.0, 0.0),
            Some(KeyframeTangent::ease_in_out_in()),
            None,
        ));
        accent
            .transform
            .rotation
            .add_keyframe(Keyframe::linear(TimeCode::from_frames(0, fps), 0.0));
        accent
            .transform
            .rotation
            .add_keyframe(Keyframe::linear(TimeCode::from_frames(120, fps), 360.0));

        let mut title_card = Layer::solid(
            "layer_badge",
            "Accent Badge",
            Color::from_hex("#10B981").unwrap_or(Color::GREEN),
            400,
            120,
            TimeCode::from_frames(15, fps),
            tc150,
        );
        title_card
            .transform
            .anchor_point
            .set_value(Vec2::new(200.0, 60.0));
        title_card
            .transform
            .position
            .set_value(Vec2::new(0.0, 240.0));
        title_card
            .opacity
            .add_keyframe(Keyframe::linear(TimeCode::from_frames(15, fps), 0.0));
        title_card
            .opacity
            .add_keyframe(Keyframe::linear(TimeCode::from_frames(45, fps), 100.0));

        if let Some(comp) = self.active_composition_mut() {
            comp.name = "Main Composition".to_string();
            comp.layers.clear();
            comp.add_layer(accent).unwrap();
            comp.add_layer(title_card).unwrap();
            // Background solid last = bottom of the stack (After Effects convention)
            comp.add_layer(bg_solid).unwrap();
        }
        self.selected_layer_id = Some("layer_accent".to_string());
    }

    /// Nudge one component of a vector/color Shader Lab parameter.
    pub fn nudge_shaderlab_component(
        &mut self,
        effect_id: &str,
        param_name: &str,
        index: usize,
        delta: f32,
    ) -> Result<(), String> {
        let selected_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;
        let comp = self
            .active_composition()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer = comp
            .get_layer(&selected_id)
            .ok_or_else(|| format!("Layer {selected_id} not found"))?;
        let effect = layer
            .get_effect(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        let params = effect
            .shader_params()
            .ok_or_else(|| "Not a Shader Lab effect".to_string())?
            .to_vec();
        let param = params
            .iter()
            .find(|p| p.name == param_name)
            .ok_or_else(|| format!("Shader parameter {param_name} not found"))?;
        let step = param.step.unwrap_or(0.05);
        let cur = effect
            .resolved_shader_values()
            .into_iter()
            .find(|(n, _)| n == param_name)
            .map(|(_, v)| v);
        let bump = |x: f32| x + delta * step;
        let next = match cur {
            Some(project::ShaderParamValue::Vec2(a)) => {
                let mut b = a;
                if index < 2 {
                    b[index] = bump(b[index]);
                }
                project::ShaderParamValue::Vec2(b)
            }
            Some(project::ShaderParamValue::Vec3(a)) => {
                let mut b = a;
                if index < 3 {
                    b[index] = bump(b[index]);
                }
                project::ShaderParamValue::Vec3(b)
            }
            Some(project::ShaderParamValue::Vec4(a)) => {
                let mut b = a;
                if index < 4 {
                    b[index] = bump(b[index]);
                }
                project::ShaderParamValue::Vec4(b)
            }
            Some(project::ShaderParamValue::Color(c)) => {
                let mut b = [c.r, c.g, c.b, c.a];
                if index < 4 {
                    b[index] = (bump(b[index])).clamp(0.0, 1.0);
                }
                project::ShaderParamValue::Color(Color::rgba(b[0], b[1], b[2], b[3]))
            }
            Some(project::ShaderParamValue::Float(v)) => param.coerce_float(bump(v)),
            Some(project::ShaderParamValue::Int(v)) => param.coerce_float(v as f32 + delta),
            _ => param.coerce_float(delta),
        };
        let comp_mut = self
            .active_composition_mut()
            .ok_or_else(|| "No active composition".to_string())?;
        let layer_mut = comp_mut
            .get_layer_mut(&selected_id)
            .ok_or_else(|| format!("Layer {selected_id} not found"))?;
        let effect_mut = layer_mut
            .get_effect_mut(effect_id)
            .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
        if effect_mut.set_shader_value(param_name, next) {
            Ok(())
        } else {
            Err(format!("Shader parameter {param_name} not found"))
        }
    }

    /// Toggle whether the timeline spans the full width of the application.
    pub fn toggle_timeline_full_width(&mut self) {
        self.timeline_full_width = !self.timeline_full_width;
    }

    /// Toggle viewport snapping (top toolbar magnet).
    pub fn toggle_snapping(&mut self) {
        self.snapping = !self.snapping;
    }

    /// Nudge a Shader Lab parameter on the selected layer's effect.
    pub fn nudge_shaderlab_param(
        &mut self,
        effect_id: &str,
        param_name: &str,
        delta: f32,
    ) -> Result<(), String> {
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
        if effect.nudge_shader_value(param_name, delta) {
            Ok(())
        } else {
            Err(format!("Shader parameter {param_name} not found"))
        }
    }

    /// Set a Shader Lab parameter from a raw float (typed entry / scrub-set).
    /// Vector and color types fill from the single value via `coerce_float`;
    /// per-component keys use `set_shaderlab_component`.
    pub fn set_shaderlab_param(
        &mut self,
        effect_id: &str,
        param_name: &str,
        v: f32,
    ) -> Result<(), String> {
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
        let params = effect
            .shader_params()
            .ok_or_else(|| "Not a Shader Lab effect".to_string())?
            .to_vec();
        let param = params
            .iter()
            .find(|p| p.name == param_name)
            .ok_or_else(|| format!("Shader parameter {param_name} not found"))?;
        let value = param.coerce_float(v);
        if effect.set_shader_value(param_name, value) {
            Ok(())
        } else {
            Err(format!("Shader parameter {param_name} not found"))
        }
    }

    /// Set one component of a vector/color Shader Lab parameter.
    pub fn set_shaderlab_component(
        &mut self,
        effect_id: &str,
        param_name: &str,
        index: usize,
        v: f32,
    ) -> Result<(), String> {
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
        let resolved = effect.resolved_shader_values();
        let current = resolved
            .iter()
            .find(|(n, _)| n == param_name)
            .map(|(_, v)| v.clone());
        let params = effect
            .shader_params()
            .ok_or_else(|| "Not a Shader Lab effect".to_string())?
            .to_vec();
        let param = params
            .iter()
            .find(|p| p.name == param_name)
            .ok_or_else(|| format!("Shader parameter {param_name} not found"))?;
        let lo = param.min.unwrap_or(f32::NEG_INFINITY);
        let hi = param.max.unwrap_or(f32::INFINITY);
        let v = v.clamp(lo, hi);
        let next = match current {
            Some(project::ShaderParamValue::Vec2(mut a)) => {
                if index < 2 {
                    a[index] = v;
                }
                project::ShaderParamValue::Vec2(a)
            }
            Some(project::ShaderParamValue::Vec3(mut a)) => {
                if index < 3 {
                    a[index] = v;
                }
                project::ShaderParamValue::Vec3(a)
            }
            Some(project::ShaderParamValue::Vec4(mut a)) => {
                if index < 4 {
                    a[index] = v;
                }
                project::ShaderParamValue::Vec4(a)
            }
            Some(project::ShaderParamValue::Color(c)) => {
                let mut a = [c.r, c.g, c.b, c.a];
                if index < 4 {
                    a[index] = v.clamp(0.0, 1.0);
                }
                project::ShaderParamValue::Color(Color::rgba(a[0], a[1], a[2], a[3]))
            }
            _ => param.coerce_float(v),
        };
        if effect.set_shader_value(param_name, next) {
            Ok(())
        } else {
            Err(format!("Shader parameter {param_name} not found"))
        }
    }

    /// Nudge every component of a vector/color Shader Lab parameter
    /// together (linked-vector scrub from the vector widget).
    pub fn nudge_shaderlab_linked(
        &mut self,
        effect_id: &str,
        param_name: &str,
        delta: f32,
    ) -> Result<(), String> {
        let selected_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;
        let count = {
            let comp = self
                .active_composition()
                .ok_or_else(|| "No active composition".to_string())?;
            let layer = comp
                .get_layer(&selected_id)
                .ok_or_else(|| format!("Layer {selected_id} not found"))?;
            let effect = layer
                .get_effect(effect_id)
                .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
            let params = effect
                .shader_params()
                .ok_or_else(|| "Not a Shader Lab effect".to_string())?
                .to_vec();
            let param = params
                .iter()
                .find(|p| p.name == param_name)
                .ok_or_else(|| format!("Shader parameter {param_name} not found"))?;
            param.param_type.components()
        };
        for i in 0..count {
            let _ = self.nudge_shaderlab_component(effect_id, param_name, i, delta);
        }
        Ok(())
    }

    /// Set every component of a vector/color Shader Lab parameter to one
    /// value (linked-vector typed entry), in a single undo step.
    pub fn set_shaderlab_all_components(
        &mut self,
        effect_id: &str,
        param_name: &str,
        v: f32,
    ) -> Result<(), String> {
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
        let params = effect
            .shader_params()
            .ok_or_else(|| "Not a Shader Lab effect".to_string())?
            .to_vec();
        let param = params
            .iter()
            .find(|p| p.name == param_name)
            .ok_or_else(|| format!("Shader parameter {param_name} not found"))?;
        let lo = param.min.unwrap_or(f32::NEG_INFINITY);
        let hi = param.max.unwrap_or(f32::INFINITY);
        let v = v.clamp(lo, hi);
        let next = match param.param_type {
            project::ShaderParamType::Vec2 => project::ShaderParamValue::Vec2([v, v]),
            project::ShaderParamType::Vec3 => project::ShaderParamValue::Vec3([v, v, v]),
            project::ShaderParamType::Vec4 => project::ShaderParamValue::Vec4([v, v, v, v]),
            project::ShaderParamType::Color => project::ShaderParamValue::Color(Color::rgba(
                v.clamp(0.0, 1.0),
                v.clamp(0.0, 1.0),
                v.clamp(0.0, 1.0),
                1.0,
            )),
            _ => param.coerce_float(v),
        };
        if effect.set_shader_value(param_name, next) {
            Ok(())
        } else {
            Err(format!("Shader parameter {param_name} not found"))
        }
    }

    /// Set several color fields on one effect atomically (gradient editor
    /// presets / stop reversal = one undo step).
    pub fn set_effect_color_pair(
        &mut self,
        layer_id: &str,
        effect_id: &str,
        pairs: &[(&str, Color)],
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
        for (field, color) in pairs {
            if !(effect.set_color_value(field, *color) || effect.set_stock_color(field, *color)) {
                return Err(format!(
                    "Color field {field} not found on effect {effect_id}"
                ));
            }
        }
        Ok(())
    }

    /// Validate and apply new Shader Lab source on the selected layer.
    /// Success swaps in the source (UI regenerates); failure keeps the
    /// last-good source running and records the error for the panel.
    pub fn apply_shader_source(&mut self, effect_id: &str, source: &str) -> Result<(), String> {
        self.checkpoint();
        let selected_id = self
            .selected_layer_id
            .clone()
            .ok_or_else(|| "No layer selected".to_string())?;
        match renderer::shader_lab::compile_source(source) {
            Err(msg) => {
                let comp = self
                    .active_composition_mut()
                    .ok_or_else(|| "No active composition".to_string())?;
                let layer = comp
                    .get_layer_mut(&selected_id)
                    .ok_or_else(|| format!("Layer {selected_id} not found"))?;
                let effect = layer
                    .get_effect_mut(effect_id)
                    .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
                effect.set_shader_error(Some(msg.clone()));
                Err(msg)
            }
            Ok(_) => {
                let comp = self
                    .active_composition_mut()
                    .ok_or_else(|| "No active composition".to_string())?;
                let layer = comp
                    .get_layer_mut(&selected_id)
                    .ok_or_else(|| format!("Layer {selected_id} not found"))?;
                let effect = layer
                    .get_effect_mut(effect_id)
                    .ok_or_else(|| format!("Effect {effect_id} not found on layer"))?;
                effect.set_shader_source(source);
                Ok(())
            }
        }
    }

    /// Apply typed text from the value editor to the open scrub key.
    /// Accepts plain numbers, arithmetic expressions ("1920/2", "100+50"),
    /// relative modifiers ("+=10", "-=5", "*2", "/2"), and unit suffixes ("px", "%", "deg").
    /// Returns true when a value was applied.
    pub fn commit_typed_value(&mut self, text: &str) -> bool {
        let Some(prop) = self.value_edit_key.clone() else {
            return false;
        };
        // Graph key values: "gk:{layer_id}:{path}:{ms}" retimes nothing —
        // keeps the key's time and writes only the value.
        if let Some(rest) = prop.strip_prefix("gk:") {
            let (meta, ms) = match rest.rsplit_once(':') {
                Some(v) => v,
                None => return false,
            };
            let (lid, path) = match meta.split_once(':') {
                Some(v) => v,
                None => return false,
            };
            let at_s = ms.parse::<i64>().map(|m| m as f64 / 1000.0).unwrap_or(0.0);
            let Some(v) =
                parse_numeric_expression(text, self.graph_key_current_value(lid, path, at_s))
            else {
                return false;
            };
            return self.move_graph_keyframe(lid, path, at_s, at_s, v);
        }
        let current = if let Some(rest) = prop.strip_prefix("tl:") {
            if let Some((lid, key)) = rest.split_once(':') {
                self.timeline_current_value(lid, key)
            } else {
                None
            }
        } else {
            self.scrub_current_value(&prop)
        };
        let Some(v) = parse_numeric_expression(text, current) else {
            return false;
        };
        self.checkpoint();
        if let Some(rest) = prop.strip_prefix("tl:") {
            if let Some((lid, key)) = rest.split_once(':') {
                return self.set_timeline_value(lid, key, v);
            }
            return false;
        }
        self.set_scrub_value(&prop, v)
    }

    /// Close keyboard entry, dropping the editor. Returns true when open.
    /// Also ends fast-preview: the next render recomputes full quality.
    pub fn end_value_edit_state(&mut self) -> bool {
        self.preview_fast = false;
        if self.value_edit_key.is_some() || self.value_editor.is_some() {
            self.value_edit_key = None;
            self.value_editor = None;
            self.value_editor_sub = None;
            true
        } else {
            false
        }
    }

    /// Return reference to the active composition.
    pub fn active_composition(&self) -> Option<&Composition> {
        self.project.get_composition(&self.active_comp_id)
    }

    /// Return mutable reference to the active composition.
    pub fn active_composition_mut(&mut self) -> Option<&mut Composition> {
        {
            let id = self.active_comp_id.clone();
            self.project_mut().get_composition_mut(&id)
        }
    }

    /// Return reference to the currently selected layer.
    pub fn selected_layer(&self) -> Option<&Layer> {
        let comp = self.active_composition()?;
        let sel_id = self.selected_layer_id.as_ref()?;
        comp.get_layer(sel_id)
    }

    /// Return mutable reference to the currently selected layer.
    pub fn selected_layer_mut(&mut self) -> Option<&mut Layer> {
        let sel_id = self.selected_layer_id.clone()?;
        let comp = self.active_composition_mut()?;
        comp.get_layer_mut(&sel_id)
    }

    /// Set the selected layer ID.
    pub fn select_layer(&mut self, layer_id: Option<String>) {
        self.selected_layer_id = layer_id;
    }
}
