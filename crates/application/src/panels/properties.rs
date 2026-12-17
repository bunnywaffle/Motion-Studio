// Split from panels.rs (Phase 3): shared helpers stay in mod.rs.
use super::*;
use crate::state::{EditorState, EditorTool, PathDrawMode};
use gpui_kit::assets::IconName;
use gpui_kit::base::IndexPath;
use gpui_kit::base::{h_flex, v_flex, Positioner, StyledExt, TestSupportExt};
use gpui_kit::component::button::Button;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Selectable;
use gpui_kit::component::Sizable;
use project::shader::{presets as shader_presets, ShaderParamValue};
use project::{Color, EffectType, LayerSource, ShapeType};
use std::collections::HashMap;
use std::collections::HashSet;

// --- 3. Properties Panel ---

/// Retained ShaderLab enum combobox states, keyed by (effect, param).
type ComboStatesMap =
    HashMap<(String, String, usize), Entity<ComboboxState<SearchableVec<String>>>>;

pub struct PropertiesPanel {
    focus_handle: FocusHandle,
    state: Entity<EditorState>,
    _subscription: Subscription,
    pub context_menu: Option<(String, String, Point<Pixels>)>,
    pub scrub_prop: Option<String>,
    pub scrub_last_x: Option<f32>,
    /// True once the current scrub drag has moved (distinguishes scrub-drag
    /// from click-to-type on a value field).
    pub scrub_moved: bool,
    /// Collapsible section states (true = expanded, false = collapsed)
    pub source_expanded: bool,
    /// Shape STROKE parameter group (ends/joins/trim/dash).
    pub stroke_section_expanded: bool,
    /// Shape Width Profile (taper) group.
    pub profile_section_expanded: bool,
    pub transform_expanded: bool,
    pub switches_expanded: bool,
    pub effects_expanded: bool,
    pub masks_expanded: bool,
    pub tools_expanded: bool,
    /// AE text inspector twirl-downs (`true` = collapsed).
    /// Keys: `character`, `paragraph`, `stroke`, `path`.
    pub text_collapsed: HashSet<&'static str>,
    /// Collapsed applied-effect cards by effect id (empty = all expanded).
    pub fx_collapsed: HashSet<String>,
    /// Effect card reorder drag: (effect id, from-index).
    pub fx_drag: Option<(String, usize)>,
    /// Hovered card index as drop target while reordering.
    pub fx_hover: Option<usize>,
    /// Window-y where the effect reorder press started (threshold gate).
    pub fx_start_y: f32,
    /// Collapsed Shader Lab parameter groups (`effect_id:group`).
    pub fx_group_collapsed: HashSet<String>,
    /// Effect ID with the Shader Lab source editor open (`None` = closed).
    pub shader_editor_open: Option<String>,
    /// Live Shader Lab source editor (single open editor; re-created when
    /// the opened effect or its source hash changes so Apply refreshes it).
    pub shader_editor: Option<Entity<TextareaState>>,
    pub shader_editor_key: Option<(String, u64)>,
    /// Mask Shape dialog target `(layer_id, mask_id)` (`None` = closed).
    pub mask_shape_open: Option<(String, String)>,
    /// Live numeric editors for the Mask Shape dialog (created on open).
    pub mask_shape_editors: Option<MaskShapeEditors>,
    /// Mask being renamed + its live editor (`None` = not renaming).
    pub mask_rename_editor: Option<MaskRenameEditor>,
    /// Auto-trace options disclosure in the Masks card.
    pub trace_open: bool,
    /// Pending Auto-trace options (mirrors the AE dialog; Run applies).
    pub trace_opts: project::AutoTraceOptions,
    /// Last auto-trace error shown under the Trace block.
    pub trace_error: Option<String>,
    /// Armed shape-clipboard source layer for cross-layer Shape→Mask.
    pub shape_clipboard: Option<String>,
    /// Retained Combobox states per ShaderLab enum param
    /// (`effect_id`, `param`, selected index).
    pub combo_states: ComboStatesMap,
    /// Confirm subscriptions for the retained Combobox states.
    pub combo_subs: HashMap<(String, String, usize), Subscription>,
    /// Linked vector widgets (`effect_id:param` present = linked).
    pub vec_link: HashSet<String>,
    /// Selected gradient-editor stop per effect id.
    pub gradient_stop: HashMap<String, usize>,
    /// In-progress gradient stop drag (None = idle).
    pub gradient_drag: Option<GradientDrag>,
    /// Color picker with an in-progress drag: panel-root mouse handlers
    /// service its moves (per-element handlers drop fast drags that leave
    /// the small SV/slider hit areas).
    pub(crate) color_drag: Option<Entity<InspectorColorPicker>>,
    /// Gradient bar geometry (origin_x, width, window px) per editor prefix.
    pub gradient_bar_bounds: HashMap<String, (f32, f32)>,
    /// Selected curve-editor point per editor key.
    pub curve_selected: HashMap<String, usize>,
    /// In-progress curve point drag (None = idle).
    pub curve_drag: Option<CurveDrag>,
    /// Curve plot geometry (origin_x, origin_y, width, height, window px).
    pub curve_bounds: HashMap<String, (f32, f32, f32, f32)>,
    /// Active 3-mode color picker key: e.g. "text_fill", "text_stroke", "solid_color" (None = closed).
    pub active_color_picker: Option<String>,
    /// Color mode per key: "none" | "color" | "gradient"
    pub color_picker_mode: HashMap<String, String>,
    /// Gradient angle per key in degrees.
    pub color_picker_gradient_angle: HashMap<String, f32>,
    /// Active gradient stop index (0 or 1) per key.
    pub color_picker_gradient_stop: HashMap<String, usize>,
    /// Gradient stop colors (stop0, stop1) per key.
    pub color_picker_gradient_colors: HashMap<String, (Color, Color)>,
    /// Retained Combobox states (e.g. "text_font_family", "text_font_style").
    pub combobox_states: HashMap<String, Entity<ComboboxState<SearchableVec<String>>>>,
    /// Subscriptions for retained Combobox states.
    pub combobox_subs: HashMap<String, Subscription>,
    /// Parent Combobox option fingerprints per key (recreate on change).
    pub combobox_fp: HashMap<String, String>,
}

/// Live rename editor for one mask (Enter commits, blur/Esc cancels).
pub struct MaskRenameEditor {
    pub target: (String, String),
    pub editor: Entity<InputState>,
    pub _sub: Subscription,
}

/// Live numeric editors for the Mask Shape dialog (X/Y/W/H + kind pill).
/// Texts are cached on every keystroke (Change events) so Apply never has
/// to read entities from inside event handlers.
pub struct MaskShapeEditors {
    pub target: (String, String),
    pub kind: project::MaskShapeKind,
    pub x: Entity<InputState>,
    pub y: Entity<InputState>,
    pub w: Entity<InputState>,
    pub h: Entity<InputState>,
    pub x_text: String,
    pub y_text: String,
    pub w_text: String,
    pub h_text: String,
    pub _subs: Vec<Subscription>,
}

/// Cloneable render snapshot of the open Mask Shape dialog (the live
/// struct holds Subscriptions, so the section gets entities only).
#[derive(Clone)]
pub struct MaskShapeView {
    pub target: (String, String),
    pub kind: project::MaskShapeKind,
    pub x: Entity<InputState>,
    pub y: Entity<InputState>,
    pub w: Entity<InputState>,
    pub h: Entity<InputState>,
}

/// Cloneable render snapshot of the active mask rename editor.
#[derive(Clone)]
pub struct MaskRenameView {
    pub target: (String, String),
    pub editor: Entity<InputState>,
}

/// Render snapshot for the automatic effect widgets (the panel is
/// borrowed by render, so link/stop state crosses by clone).
#[derive(Clone, Default)]
pub struct PropUi {
    /// Linked vector widgets (`effect_id:param` present = linked).
    pub vec_link: HashSet<String>,
    /// Selected gradient-editor stop per effect id.
    pub gradient_stop: HashMap<String, usize>,
    /// Selected curve-editor point per editor key.
    pub curve_selected: HashMap<String, usize>,
}

/// Target of the shared N-stop gradient editor (see
/// `widgets::gradient_editor`): either a Gradient Ramp effect ramp or a
/// layer fill slot (`text_fill`, `text_stroke`, `shape_fill`,
/// `solid_color`).
#[derive(Clone, Debug, PartialEq)]
pub enum GradientTarget {
    Effect { layer_id: String, eff_id: String },
    Fill { layer_id: String, key: String },
}

/// Commit target for the reusable curve editor. New parametric features
/// add variants here (mirrors [`GradientTarget`]).
#[derive(Clone, Debug, PartialEq)]
pub enum CurveTarget {
    /// Stroke width profile on a shape layer.
    StrokeProfile { layer_id: String },
    /// Master tone curve on a Curves effect.
    EffectCurve { layer_id: String, eff_id: String },
}

impl GradientTarget {
    /// Stable test-id / bar-bounds prefix. Effect targets reuse the raw
    /// effect id so historic ids (`gradient_stop0_{eff}`,
    /// `gradient_reverse_{eff}`) keep working.
    pub fn id_prefix(&self) -> String {
        match self {
            Self::Effect { eff_id, .. } => eff_id.clone(),
            Self::Fill { key, .. } => key.clone(),
        }
    }
}

/// In-progress gradient stop drag, serviced by the panel-root mouse
/// handlers (same pattern as scalar scrub: diamonds start it, moves commit
/// offsets, up/out ends it).
#[derive(Clone, Debug)]
pub struct GradientDrag {
    pub target: GradientTarget,
    pub index: usize,
    pub moved: bool,
    /// Last committed offset: mousemove packets that don't move past this
    /// (high-polling mice emit hundreds per frame) skip the commit.
    pub last_t: f32,
}

/// In-progress curve-editor point drag (mirrors [`GradientDrag`]).
#[derive(Clone, Debug)]
pub struct CurveDrag {
    pub target: CurveTarget,
    /// Editor key (selection + bounds scope), e.g. `stroke_profile_{lid}`.
    pub key: String,
    pub index: usize,
    pub moved: bool,
    /// Y range top of the owning editor (width profiles 2.0, tone 1.0).
    pub y_max: f32,
}

struct TextInspectorInputs {
    text: Entity<InputState>,
    font_family: Entity<InputState>,
    font_size: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

pub(crate) use crate::color_editor::InspectorColorPicker;

impl PropertiesPanel {
    pub fn new(state: Entity<EditorState>, cx: &mut Context<Self>) -> Self {
        let _subscription = cx.observe(&state, |_this, _state, cx| {
            cx.notify();
        });
        Self {
            focus_handle: cx.focus_handle(),
            state,
            _subscription,
            context_menu: None,
            scrub_prop: None,
            scrub_last_x: None,
            scrub_moved: false,
            source_expanded: true,
            stroke_section_expanded: true,
            profile_section_expanded: false,
            transform_expanded: true,
            switches_expanded: false,
            effects_expanded: true,
            masks_expanded: true,
            tools_expanded: false,
            text_collapsed: HashSet::new(),
            fx_collapsed: HashSet::new(),
            fx_drag: None,
            fx_hover: None,
            fx_start_y: 0.0,
            fx_group_collapsed: HashSet::new(),
            shader_editor_open: None,
            shader_editor: None,
            shader_editor_key: None,
            mask_shape_open: None,
            mask_shape_editors: None,
            mask_rename_editor: None,
            trace_open: false,
            trace_opts: project::AutoTraceOptions::default(),
            trace_error: None,
            shape_clipboard: None,
            combo_states: HashMap::new(),
            combo_subs: HashMap::new(),
            vec_link: HashSet::new(),
            gradient_stop: HashMap::new(),
            gradient_drag: None,
            color_drag: None,
            gradient_bar_bounds: HashMap::new(),
            curve_selected: HashMap::new(),
            curve_drag: None,
            curve_bounds: HashMap::new(),
            active_color_picker: None,
            color_picker_mode: HashMap::new(),
            color_picker_gradient_angle: HashMap::new(),
            color_picker_gradient_stop: HashMap::new(),
            color_picker_gradient_colors: HashMap::new(),
            combobox_states: HashMap::new(),
            combobox_subs: HashMap::new(),
            combobox_fp: HashMap::new(),
        }
    }

    pub fn close_context_menu(&mut self) {
        self.context_menu = None;
    }

    pub fn standalone(cx: &mut Context<Self>) -> Self {
        let state = cx.new(|_| EditorState::new());
        Self::new(state, cx)
    }

    pub fn apply_scrub_delta(&mut self, prop: &str, dx: f32, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            s.preview_fast = true;
            match prop {
                "anchor_x" => s.nudge_anchor(dx * 1.0, 0.0),
                "anchor_y" => s.nudge_anchor(0.0, dx * 1.0),
                "pos_x" => s.nudge_position(dx * 1.0, 0.0),
                "pos_y" => s.nudge_position(0.0, dx * 1.0),
                "scale_x" => s.nudge_scale(dx * 0.5, 0.0),
                "scale_y" => s.nudge_scale(0.0, dx * 0.5),
                "scale_u" => s.nudge_scale(dx * 0.5, 0.0),
                "rotation" => s.nudge_rotation(dx * 0.5),
                "opacity" => s.nudge_opacity(dx * 0.5),
                "solid_w" => {
                    if let Some(l) = s.selected_layer_mut() {
                        if let LayerSource::Solid { width, .. } = &mut l.source {
                            *width = (*width as f32 + dx * 2.0).max(1.0) as u32;
                        }
                    }
                }
                "solid_h" => {
                    if let Some(l) = s.selected_layer_mut() {
                        if let LayerSource::Solid { height, .. } = &mut l.source {
                            *height = (*height as f32 + dx * 2.0).max(1.0) as u32;
                        }
                    }
                }
                "font_size" => {
                    if let Some(lid) = s.selected_layer_id.clone() {
                        let _ = s.nudge_layer_font_size(&lid, dx * 0.5);
                    }
                }
                "rect_w" => {
                    if let Some(lid) = s.selected_layer_id.clone() {
                        // Linked Size scales proportionally (typed entry
                        // in set_scrub_value mirrors this). Nudge (not set)
                        // so drags don't flood the undo history.
                        let (w, h, linked) = match s.selected_layer().map(|l| &l.source) {
                            Some(LayerSource::Shape {
                                shape_type:
                                    ShapeType::Rectangle {
                                        width,
                                        height,
                                        size_linked,
                                        ..
                                    },
                            }) => (width.value, height.value, *size_linked),
                            _ => (0.0, 0.0, false),
                        };
                        let nw = (w + dx * 2.0).max(1.0);
                        let nh = if linked && w > 0.0 {
                            (h * nw / w).max(1.0)
                        } else {
                            h.max(1.0)
                        };
                        let _ = s.nudge_layer_rect_dimensions(&lid, nw - w, nh - h, 0.0);
                    }
                }
                "rect_h" => {
                    if let Some(lid) = s.selected_layer_id.clone() {
                        let (w, h, linked) = match s.selected_layer().map(|l| &l.source) {
                            Some(LayerSource::Shape {
                                shape_type:
                                    ShapeType::Rectangle {
                                        width,
                                        height,
                                        size_linked,
                                        ..
                                    },
                            }) => (width.value, height.value, *size_linked),
                            _ => (0.0, 0.0, false),
                        };
                        let nh = (h + dx * 2.0).max(1.0);
                        let nw = if linked && h > 0.0 {
                            (w * nh / h).max(1.0)
                        } else {
                            w.max(1.0)
                        };
                        let _ = s.nudge_layer_rect_dimensions(&lid, nw - w, nh - h, 0.0);
                    }
                }
                "rect_cr" => {
                    if let Some(lid) = s.selected_layer_id.clone() {
                        let _ = s.nudge_layer_rect_dimensions(&lid, 0.0, 0.0, dx * 0.5);
                    }
                }
                "ellipse_rx" => {
                    if let Some(lid) = s.selected_layer_id.clone() {
                        let _ = s.nudge_layer_ellipse_radii(&lid, dx * 1.0, 0.0);
                    }
                }
                "ellipse_ry" => {
                    if let Some(lid) = s.selected_layer_id.clone() {
                        let _ = s.nudge_layer_ellipse_radii(&lid, 0.0, dx * 1.0);
                    }
                }
                // Ellipse Size row drags diameters (halved into radii),
                // linked proportionally like rectangles.
                "ellipse_sw" => {
                    if let Some(lid) = s.selected_layer_id.clone() {
                        let (rx, ry, linked) = match s.selected_layer().map(|l| &l.source) {
                            Some(LayerSource::Shape {
                                shape_type:
                                    ShapeType::Ellipse {
                                        radius_x,
                                        radius_y,
                                        size_linked,
                                        ..
                                    },
                            }) => (radius_x.value, radius_y.value, *size_linked),
                            _ => (0.0, 0.0, false),
                        };
                        let nrx = (rx + dx * 1.0).max(1.0);
                        let nry = if linked && rx > 0.0 {
                            (ry * nrx / rx).max(1.0)
                        } else {
                            ry.max(1.0)
                        };
                        let _ = s.nudge_layer_ellipse_radii(&lid, nrx - rx, nry - ry);
                    }
                }
                "ellipse_sh" => {
                    if let Some(lid) = s.selected_layer_id.clone() {
                        let (rx, ry, linked) = match s.selected_layer().map(|l| &l.source) {
                            Some(LayerSource::Shape {
                                shape_type:
                                    ShapeType::Ellipse {
                                        radius_x,
                                        radius_y,
                                        size_linked,
                                        ..
                                    },
                            }) => (radius_x.value, radius_y.value, *size_linked),
                            _ => (0.0, 0.0, false),
                        };
                        let nry = (ry + dx * 1.0).max(1.0);
                        let nrx = if linked && ry > 0.0 {
                            (rx * nry / ry).max(1.0)
                        } else {
                            rx.max(1.0)
                        };
                        let _ = s.nudge_layer_ellipse_radii(&lid, nrx - rx, nry - ry);
                    }
                }
                "shape_stroke_width" => {
                    if let Some(lid) = s.selected_layer_id.clone() {
                        let cur = s.scrub_current_value("shape_stroke_width").unwrap_or(0.0);
                        let _ = s.set_layer_shape_stroke_width(&lid, cur + dx * 1.0);
                    }
                }
                "shape_dash" | "shape_dash_gap" | "shape_dash_offset" => {
                    if let Some(lid) = s.selected_layer_id.clone() {
                        let field = match prop {
                            "shape_dash_gap" => "dash_gap",
                            "shape_dash_offset" => "dash_offset",
                            _ => "dash",
                        };
                        let cur = s.scrub_current_value(prop).unwrap_or(0.0);
                        let _ = s.set_layer_shape_dash(&lid, field, cur + dx * 1.0);
                    }
                }
                "font_weight" | "text_weight" => {
                    if let Some(lid) = s.selected_layer_id.clone() {
                        let cur = match s.selected_layer().map(|l| &l.source) {
                            Some(LayerSource::Text { weight, .. }) => *weight as f32,
                            _ => 400.0,
                        };
                        let new_w = (cur + dx * 10.0).clamp(100.0, 900.0).round() as u16;
                        let _ = s.set_layer_font_weight(&lid, new_w);
                    }
                }
                other => {
                    if let Some((key_head, rest)) = other.split_once(':') {
                        if key_head.starts_with("text_")
                            && rest.starts_with(|c: char| c.is_ascii_digit())
                        {
                            // text_scalar key: `text_tracking:<mult100>`.
                            if let Some(lid) = s.selected_layer_id.clone() {
                                let field = match key_head {
                                    "text_tracking" => "tracking",
                                    "text_leading" => "leading",
                                    "text_stroke_w" => "stroke_width",
                                    "text_baseline" => "baseline_shift",
                                    "text_box_h" => "box_height",
                                    _ => "box_width",
                                };
                                let cur = s.scrub_current_value(key_head).unwrap_or(0.0);
                                let mult = rest.parse::<f32>().unwrap_or(50.0) / 100.0;
                                let _ = s.set_layer_text_scalar(&lid, field, cur + dx * mult);
                            }
                            return;
                        }
                    }
                    if let Some(rest) = other.strip_prefix("slcl:") {
                        // Linked vector scrub: slcl:<eff>:<name> (all
                        // components together; see the vector widget).
                        let parts: Vec<&str> = rest.split(':').collect();
                        if parts.len() >= 2 {
                            if let (Some(eff), Some(name)) = (parts.first(), parts.get(1)) {
                                let _ = s.nudge_shaderlab_linked(eff, name, dx * 0.25);
                            }
                        }
                    } else if let Some(rest) = other.strip_prefix("slc:") {
                        // Shader Lab vector/color component: slc:<eff>:<name>:<idx>
                        let parts: Vec<&str> = rest.split(':').collect();
                        if parts.len() >= 3 {
                            if let (Some(eff), Some(name), Ok(idx)) = (
                                parts.first(),
                                parts.get(1),
                                parts.get(2).unwrap_or(&"0").parse::<usize>(),
                            ) {
                                let _ = s.nudge_shaderlab_component(eff, name, idx, dx * 0.25);
                            }
                        }
                    } else if let Some(rest) = other.strip_prefix("sl:") {
                        // Shader Lab scalar: sl:<eff>:<name>
                        let parts: Vec<&str> = rest.split(':').collect();
                        if parts.len() >= 2 {
                            let _ = s.nudge_shaderlab_param(parts[0], parts[1], dx);
                        }
                    } else if let Some(rest) = other.strip_prefix("fx:") {
                        let parts: Vec<&str> = rest.split(':').collect();
                        if parts.len() >= 2 {
                            let eff_id = parts[0];
                            let param = parts[1];
                            let mult = parts
                                .get(2)
                                .and_then(|m| m.parse::<f32>().ok())
                                .unwrap_or(50.0)
                                / 100.0;
                            let _ = s.nudge_effect_param(eff_id, param, dx * mult);
                        }
                    } else if let Some(rest) = other.strip_prefix("mask:") {
                        // mask:<layer>:<mask>:<param>[:<mult100>]
                        let parts: Vec<&str> = rest.split(':').collect();
                        if parts.len() >= 3 {
                            let mult = parts
                                .get(3)
                                .and_then(|m| m.parse::<f32>().ok())
                                .unwrap_or(50.0)
                                / 100.0;
                            let _ = s.nudge_mask_param(parts[0], parts[1], parts[2], dx * mult);
                        }
                    }
                }
            }
            cx.notify();
        });
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn state(&self) -> &Entity<EditorState> {
        &self.state
    }

    /// Open keyboard entry for a scrub value (After Effects-style click-type).
    /// Creates a prefilled single-line editor, subscribes for commit (typing,
    /// Enter) and dismiss (focus loss), and focuses it. Edit-session state
    /// lives on `EditorState` (freely readable during render).
    pub fn begin_value_edit(&mut self, prop: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.end_value_edit(cx);
        let initial = self
            .state
            .read(cx)
            .scrub_current_value(prop)
            .map(|v| {
                if (v - v.round()).abs() < 1e-4 {
                    format!("{}", v.round() as i64)
                } else {
                    format!("{v:.2}")
                }
            })
            .unwrap_or_default();
        // Prefill inside the entity constructor and select all text so typing
        // immediately replaces the existing number instead of appending to it.
        let editor = cx.new(|cx| {
            let mut st = InputState::new(window, cx);
            st.set_value(initial, window, cx);
            st.select_all(window, cx);
            st
        });
        let st = self.state.clone();
        let sub = cx.subscribe(
            &editor,
            move |_: &mut Self, input: Entity<InputState>, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    let text = input.read(cx).value().trim().to_string();
                    st.update(cx, |s, cx| {
                        if s.value_edit_key.is_some() {
                            s.commit_typed_value(&text);
                            s.end_value_edit_state();
                            cx.notify();
                        }
                    });
                }
                _ => {}
            },
        );
        let handle = editor.read(cx).focus_handle(cx);
        self.state.update(cx, |s, _| {
            s.value_edit_key = Some(prop.to_string());
            s.value_editor = Some(editor);
            s.value_editor_sub = Some(sub);
        });
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Close keyboard entry without further changes.
    pub fn end_value_edit(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            if s.end_value_edit_state() {
                cx.notify();
            }
        });
    }

    /// Open the Mask Shape dialog for one mask (numeric Rectangle/Ellipse
    /// bounding box, After Effects: Layer > Mask > Mask Shape). Editors are
    /// prefilled from the mask's current bounds.
    pub fn open_mask_shape_dialog(
        &mut self,
        lid: &str,
        mid: &str,
        kind: project::MaskShapeKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (x, y, w, h) = self
            .state
            .read(cx)
            .active_composition()
            .and_then(|c| c.get_layer(lid))
            .and_then(|l| l.get_mask(mid))
            .and_then(|m| m.path.value.bounds())
            .map(|(mn, mx)| (mn.x, mn.y, mx.x - mn.x, mx.y - mn.y))
            .unwrap_or((0.0, 0.0, 200.0, 200.0));
        let fmt = |v: f32| {
            if (v - v.round()).abs() < 1e-4 {
                format!("{}", v.round() as i64)
            } else {
                format!("{v:.1}")
            }
        };
        let mk = |slot: u8,
                  v: String,
                  window: &mut Window,
                  cx: &mut Context<Self>|
         -> (Entity<InputState>, Subscription) {
            let editor = cx.new(|cx| {
                let mut st = InputState::new(window, cx);
                st.set_value(v, window, cx);
                st
            });
            let sub = cx.subscribe(
                &editor,
                move |this: &mut Self, input: Entity<InputState>, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = input.read(cx).value().to_string();
                        if let Some(ed) = this.mask_shape_editors.as_mut() {
                            match slot {
                                0 => ed.x_text = text,
                                1 => ed.y_text = text,
                                2 => ed.w_text = text,
                                _ => ed.h_text = text,
                            }
                        }
                        cx.notify();
                    }
                },
            );
            (editor, sub)
        };
        let (x, y, w, h) = (fmt(x), fmt(y), fmt(w), fmt(h));
        let (xe, xs) = mk(0, x.clone(), window, cx);
        let (ye, ys) = mk(1, y.clone(), window, cx);
        let (we, ws) = mk(2, w.clone(), window, cx);
        let (he, hs) = mk(3, h.clone(), window, cx);
        self.mask_shape_editors = Some(MaskShapeEditors {
            target: (lid.to_string(), mid.to_string()),
            kind,
            x: xe,
            y: ye,
            w: we,
            h: he,
            x_text: x,
            y_text: y,
            w_text: w,
            h_text: h,
            _subs: vec![xs, ys, ws, hs],
        });
        if let Some(ed) = self.mask_shape_editors.as_ref().map(|e| e.x.clone()) {
            let handle = ed.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    /// Begin renaming one mask (Enter commits, blur cancels).
    pub fn begin_mask_rename(
        &mut self,
        lid: &str,
        mid: &str,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = cx.new(|cx| {
            let mut st = InputState::new(window, cx);
            st.set_value(initial, window, cx);
            st
        });
        let st = self.state.clone();
        let (lid_s, mid_s) = (lid.to_string(), mid.to_string());
        let sub = cx.subscribe(
            &editor,
            move |this: &mut Self, input: Entity<InputState>, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let text = input.read(cx).value().trim().to_string();
                    st.update(cx, |s, cx| {
                        let _ = s.rename_mask(&lid_s, &mid_s, &text);
                        cx.notify();
                    });
                    this.mask_rename_editor = None;
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.mask_rename_editor = None;
                    cx.notify();
                }
                _ => {}
            },
        );
        self.mask_rename_editor = Some(MaskRenameEditor {
            target: (lid.to_string(), mid.to_string()),
            editor: editor.clone(),
            _sub: sub,
        });
        let handle = editor.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn scrub_field<FMinus, FPlus>(
    id: impl Into<ElementId>,
    prop_key: String,
    label: String,
    _minus_id: Option<ElementId>,
    _plus_id: Option<ElementId>,
    state: &Entity<EditorState>,
    panel_entity: &Entity<PropertiesPanel>,
    cx: &App,
    _on_minus: FMinus,
    _on_plus: FPlus,
) -> Div
where
    FMinus: Fn(&mut App) + 'static,
    FPlus: Fn(&mut App) + 'static,
{
    let panel_down = panel_entity.clone();
    let panel_rclick = panel_entity.clone();
    let state_scroll = state.clone();
    let state_fast = state.clone();
    let state_rclick = state.clone();
    let prop_for_wheel = prop_key.clone();
    let prop_for_edit = prop_key.clone();
    let prop_for_rclick = prop_key.clone();

    // After Effects-style keyboard entry: when this field is the open edit
    // target, render the live single-line editor instead of the value label.
    // (Drag-scrub and mouse-wheel still work on the label.)
    let edit_id = id.into();
    // Every scrub-keyed alias folds to the canonical dialect the graph,
    // link and base-value stores speak (one funnel, no per-site match).
    let canonical_path = crate::state::EditorState::canonical_modifier_path(prop_key.as_str());
    let sel_lid_opt = state.read(cx).selected_layer_id.clone();
    let is_linked = if let Some(ref lid) = sel_lid_opt {
        state
            .read(cx)
            .is_layer_property_linked(lid, &canonical_path)
    } else {
        false
    };
    let has_modifier = if let Some(ref lid) = sel_lid_opt {
        state
            .read(cx)
            .get_layer_modifier_graph(lid, &canonical_path)
            .is_some()
    } else {
        false
    };
    let display_label = if is_linked || has_modifier {
        if let Some(ref lid) = sel_lid_opt {
            let v = state
                .read(cx)
                .get_layer_property_live_value(lid, &canonical_path);
            match prop_key.as_str() {
                "opacity" | "scale_x" | "scale_y" | "scale_u" => format!("{:.1}%", v),
                "rotation" => format!("{:.1}°", v),
                _ => format!("{:.1}", v),
            }
        } else {
            label
        }
    } else {
        label
    };

    // Edit-session state lives on EditorState so render can read it freely
    let edit_state = state.read(cx);
    let editor_opt = edit_state.value_editor.clone();
    let is_editing = !is_linked && edit_state.value_edit_key.as_deref() == Some(prop_key.as_str());
    let value_child: AnyElement = match (is_editing, editor_opt) {
        (true, Some(editor)) => div()
            .w_full()
            .on_action({
                let st = state.clone();
                move |_: &Escape, _window: &mut Window, cx: &mut App| {
                    st.update(cx, |s, cx| {
                        if s.end_value_edit_state() {
                            cx.notify();
                        }
                    });
                }
            })
            .child(Input::new(&editor).id(edit_id.clone()).w_full())
            .into_any_element(),
        _ => {
            let mut val_view = div()
                .id(edit_id)
                .test_support()
                .px_1p5()
                .py_0p5()
                .border_1()
                .rounded_sm()
                .text_xs();

            if is_linked {
                val_view = val_view
                    .bg(ae::gunmetal())
                    .border_color(ae::danger())
                    .text_color(ae::danger())
                    .cursor_not_allowed();
            } else if has_modifier {
                val_view = val_view
                    .bg(rgba(0x9a9aa218))
                    .border_color(ae::haze())
                    .text_color(ae::silver())
                    .hover(|s| s.bg(rgba(0x9a9aa230)))
                    .cursor_col_resize();
            } else {
                val_view = val_view
                    .bg(cx.theme().muted)
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .border_color(cx.theme().border)
                    .cursor_col_resize();
            }

            if !is_linked {
                val_view = val_view
                    .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                        let curr_x = event.position.x / px(1.0);
                        let p = prop_for_edit.clone();
                        panel_down.update(cx, |this, _| {
                            this.scrub_prop = Some(p);
                            this.scrub_last_x = Some(curr_x);
                            this.scrub_moved = false;
                        });
                        // Scrubbing previews fast; release restores quality.
                        state_fast.update(cx, |s, cx| {
                            s.checkpoint();
                            s.preview_fast = true;
                            cx.notify();
                        });
                    })
                    .on_scroll_wheel(move |event, _window, cx| {
                        let dy = match event.delta {
                            ScrollDelta::Pixels(p) => p.y / px(1.0),
                            ScrollDelta::Lines(l) => l.y * 5.0,
                        };
                        if dy != 0.0 {
                            let step = if dy > 0.0 { 1.0 } else { -1.0 };
                            let pk = prop_for_wheel.clone();
                            state_scroll.update(cx, |s, cx| {
                                // Discrete wheel step = one undoable nudge.
                                s.checkpoint();
                                match pk.as_str() {
                                    "anchor_x" => s.nudge_anchor(step, 0.0),
                                    "anchor_y" => s.nudge_anchor(0.0, step),
                                    "pos_x" => s.nudge_position(step, 0.0),
                                    "pos_y" => s.nudge_position(0.0, step),
                                    "scale_x" => s.nudge_scale(step * 0.5, 0.0),
                                    "scale_y" => s.nudge_scale(0.0, step * 0.5),
                                    "scale_u" => s.nudge_scale(step * 0.5, 0.0),
                                    "rotation" => s.nudge_rotation(step * 0.5),
                                    "opacity" => s.nudge_opacity(step * 0.5),
                                    other => {
                                        if let Some(rest) = other.strip_prefix("slc:") {
                                            let parts: Vec<&str> = rest.split(':').collect();
                                            if parts.len() >= 3 {
                                                if let Ok(idx) = parts[2].parse::<usize>() {
                                                    let _ = s.nudge_shaderlab_component(
                                                        parts[0],
                                                        parts[1],
                                                        idx,
                                                        step * 0.25,
                                                    );
                                                }
                                            }
                                        } else if let Some(rest) = other.strip_prefix("sl:") {
                                            let parts: Vec<&str> = rest.split(':').collect();
                                            if parts.len() >= 2 {
                                                let _ = s.nudge_shaderlab_param(
                                                    parts[0], parts[1], step,
                                                );
                                            }
                                        } else if let Some(rest) = other.strip_prefix("fx:") {
                                            let parts: Vec<&str> = rest.split(':').collect();
                                            if parts.len() >= 2 {
                                                let _ = s.nudge_effect_param(
                                                    parts[0],
                                                    parts[1],
                                                    step * 2.0,
                                                );
                                            }
                                        } else if let Some(rest) = other.strip_prefix("mask:") {
                                            // mask:<layer>:<mask>:<param>
                                            let parts: Vec<&str> = rest.split(':').collect();
                                            if parts.len() >= 3 {
                                                let _ = s.nudge_mask_param(
                                                    parts[0], parts[1], parts[2], step,
                                                );
                                            }
                                        }
                                    }
                                }
                                cx.notify();
                            });
                        }
                    });
            }

            val_view = val_view.on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                let sel_lid = state_rclick.read(cx).selected_layer_id.clone();
                if let Some(lid) = sel_lid {
                    let path_str = match prop_for_rclick.as_str() {
                        "anchor_x" => "transform.anchor_point.x",
                        "anchor_y" => "transform.anchor_point.y",
                        "pos_x" => "transform.position.x",
                        "pos_y" => "transform.position.y",
                        "scale_x" => "transform.scale.x",
                        "scale_y" => "transform.scale.y",
                        "rotation" => "transform.rotation",
                        "opacity" => "opacity",
                        other => other,
                    };
                    let pos = event.position;
                    panel_rclick.update(cx, |this, cx| {
                        this.context_menu = Some((lid, path_str.to_string(), pos));
                        cx.notify();
                    });
                }
            });

            if is_linked {
                val_view
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .w(px(12.))
                                    .h(px(12.))
                                    .items_center()
                                    .justify_center()
                                    .text_color(ae::danger())
                                    .child(gpui_kit::assets::IconName::Link),
                            )
                            .child(display_label),
                    )
                    .into_any_element()
            } else if has_modifier {
                let mg_lid = sel_lid_opt.clone();
                let mg_path = canonical_path.clone();
                let mg_state = state.clone();
                val_view
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .w(px(12.))
                                    .h(px(12.))
                                    .items_center()
                                    .justify_center()
                                    .text_color(ae::haze())
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.8))
                                    .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                        if let Some(ref lid) = mg_lid {
                                            crate::modifier_graph_view::open_modifier_graph_window(
                                                mg_state.clone(),
                                                lid.clone(),
                                                mg_path.clone(),
                                                window,
                                                cx,
                                            );
                                        }
                                    })
                                    .child(gpui_kit::assets::IconName::Workflow),
                            )
                            .child(display_label),
                    )
                    .into_any_element()
            } else {
                // Compact AE-style readout: dim axis prefix, bright number.
                let mut pill = h_flex().items_center().gap_1();
                if let Some((axis, value)) = display_label.split_once(": ") {
                    pill = pill
                        .child(
                            div()
                                .text_color(cx.theme().muted_foreground)
                                .child(axis.to_string()),
                        )
                        .child(div().child(value.to_string()));
                } else {
                    pill = pill.child(display_label.clone());
                }
                val_view.child(pill).into_any_element()
            }
        }
    };

    h_flex().gap_1().items_center().flex_1().child(value_child)
}

/// After Effects-style blue numeric scrubbable value label with drag-scrubbing, scroll-wheel nudging, and click-to-type.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ae_blue_scrub_field<FMinus, FPlus>(
    id: impl Into<ElementId>,
    prop_key: String,
    label: String,
    state: &Entity<EditorState>,
    panel_entity: &Entity<PropertiesPanel>,
    cx: &App,
    _on_minus: FMinus,
    _on_plus: FPlus,
) -> Div
where
    FMinus: Fn(&mut App) + 'static,
    FPlus: Fn(&mut App) + 'static,
{
    let panel_down = panel_entity.clone();
    let panel_rclick = panel_entity.clone();
    let state_scroll = state.clone();
    let state_fast = state.clone();
    let state_rclick = state.clone();
    let prop_for_wheel = prop_key.clone();
    let prop_for_edit = prop_key.clone();
    let prop_for_rclick = prop_key.clone();

    let edit_id = id.into();
    let canonical_path =
        crate::state::EditorState::canonical_modifier_path(prop_for_rclick.as_str());
    let sel_lid_opt = state.read(cx).selected_layer_id.clone();
    let is_linked = if let Some(ref lid) = sel_lid_opt {
        state
            .read(cx)
            .is_layer_property_linked(lid, &canonical_path)
    } else {
        false
    };
    let has_modifier = if let Some(ref lid) = sel_lid_opt {
        state
            .read(cx)
            .get_layer_modifier_graph(lid, &canonical_path)
            .is_some()
    } else {
        false
    };
    let display_label = if is_linked || has_modifier {
        if let Some(ref lid) = sel_lid_opt {
            let v = state
                .read(cx)
                .get_layer_property_live_value(lid, &canonical_path);
            format!("{:.1}", v)
        } else {
            label
        }
    } else {
        label
    };
    let edit_state = state.read(cx);
    let editor_opt = edit_state.value_editor.clone();
    let is_editing = !is_linked && edit_state.value_edit_key.as_deref() == Some(prop_key.as_str());

    let value_child: AnyElement = match (is_editing, editor_opt) {
        (true, Some(editor)) => div()
            .w(px(70.))
            .on_action({
                let st = state.clone();
                move |_: &Escape, _window: &mut Window, cx: &mut App| {
                    st.update(cx, |s, cx| {
                        if s.end_value_edit_state() {
                            cx.notify();
                        }
                    });
                }
            })
            .child(Input::new(&editor).id(edit_id.clone()).w(px(70.)))
            .into_any_element(),
        _ => {
            let mut val_view = div()
                .id(edit_id)
                .test_support()
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .text_xs()
                .font_medium();

            if is_linked {
                val_view = val_view
                    .text_color(ae::danger())
                    .bg(rgba(0xe4e4e720))
                    .cursor_not_allowed();
            } else if has_modifier {
                val_view = val_view
                    .text_color(ae::haze())
                    .bg(rgba(0x9a9aa220))
                    .hover(|s| s.text_color(ae::silver()).bg(rgba(0x9a9aa230)))
                    .cursor_col_resize();
            } else {
                val_view = val_view
                    .text_color(ae::haze())
                    .hover(|s| s.text_color(ae::ash()).bg(rgba(0x9a9aa220)))
                    .cursor_col_resize();
            }

            if !is_linked {
                val_view = val_view
                    .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                        let curr_x = event.position.x / px(1.0);
                        let p = prop_for_edit.clone();
                        panel_down.update(cx, |this, _| {
                            this.scrub_prop = Some(p);
                            this.scrub_last_x = Some(curr_x);
                            this.scrub_moved = false;
                        });
                        state_fast.update(cx, |s, cx| {
                            s.checkpoint();
                            s.preview_fast = true;
                            cx.notify();
                        });
                    })
                    .on_scroll_wheel(move |event, _window, cx| {
                        let dy = match event.delta {
                            ScrollDelta::Pixels(p) => p.y / px(1.0),
                            ScrollDelta::Lines(l) => l.y * 5.0,
                        };
                        if dy != 0.0 {
                            let step = if dy > 0.0 { 1.0 } else { -1.0 };
                            let pk = prop_for_wheel.clone();
                            state_scroll.update(cx, |s, cx| {
                                s.checkpoint();
                                if pk == "font_size" {
                                    if let Some(lid) = s.selected_layer_id.clone() {
                                        let _ = s.nudge_layer_font_size(&lid, step);
                                    }
                                } else if pk == "font_weight" || pk == "text_weight" {
                                    if let Some(lid) = s.selected_layer_id.clone() {
                                        let cur = match s.selected_layer().map(|l| &l.source) {
                                            Some(LayerSource::Text { weight, .. }) => {
                                                *weight as f32
                                            }
                                            _ => 400.0,
                                        };
                                        let _ = s.set_layer_font_weight(
                                            &lid,
                                            (cur + step * 50.0).clamp(100.0, 900.0).round() as u16,
                                        );
                                    }
                                } else if let Some((head, _)) = pk.split_once(':') {
                                    if let Some(lid) = s.selected_layer_id.clone() {
                                        let field = match head {
                                            "text_tracking" => "tracking",
                                            "text_leading" => "leading",
                                            "text_stroke_w" => "stroke_width",
                                            "text_baseline" => "baseline_shift",
                                            "text_box_h" => "box_height",
                                            _ => "box_width",
                                        };
                                        let cur = s.scrub_current_value(head).unwrap_or(0.0);
                                        let _ = s.set_layer_text_scalar(&lid, field, cur + step);
                                    }
                                }
                                cx.notify();
                            });
                        }
                    });
            }

            val_view = val_view.on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                let sel_lid = state_rclick.read(cx).selected_layer_id.clone();
                if let Some(lid) = sel_lid {
                    let path_str = match prop_for_rclick.as_str() {
                        "font_size" => "text.font_size",
                        other => other,
                    };
                    let pos = event.position;
                    panel_rclick.update(cx, |this, cx| {
                        this.context_menu = Some((lid, path_str.to_string(), pos));
                        cx.notify();
                    });
                }
            });

            if is_linked {
                val_view
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .w(px(12.))
                                    .h(px(12.))
                                    .items_center()
                                    .justify_center()
                                    .text_color(ae::danger())
                                    .child(gpui_kit::assets::IconName::Link),
                            )
                            .child(display_label),
                    )
                    .into_any_element()
            } else if has_modifier {
                let mg_lid = sel_lid_opt.clone();
                let mg_path = canonical_path.clone();
                let mg_state = state.clone();
                val_view
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .w(px(12.))
                                    .h(px(12.))
                                    .items_center()
                                    .justify_center()
                                    .text_color(ae::haze())
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.8))
                                    .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                        if let Some(ref lid) = mg_lid {
                                            crate::modifier_graph_view::open_modifier_graph_window(
                                                mg_state.clone(),
                                                lid.clone(),
                                                mg_path.clone(),
                                                window,
                                                cx,
                                            );
                                        }
                                    })
                                    .child(gpui_kit::assets::IconName::Workflow),
                            )
                            .child(display_label),
                    )
                    .into_any_element()
            } else {
                // Compact AE-style readout: dim axis prefix, bright number.
                let mut pill = h_flex().items_center().gap_1();
                if let Some((axis, value)) = display_label.split_once(": ") {
                    pill = pill
                        .child(
                            div()
                                .text_color(cx.theme().muted_foreground)
                                .child(axis.to_string()),
                        )
                        .child(div().child(value.to_string()));
                } else {
                    pill = pill.child(display_label.clone());
                }
                val_view.child(pill).into_any_element()
            }
        }
    };

    h_flex().items_center().child(value_child)
}

/// Swatch supporting 3 modes: None (white box with red diagonal slash), Solid Color, or Gradient.
pub(crate) fn render_color_swatch<F>(
    id: impl Into<ElementId>,
    color: Color,
    mode: &str,
    gradient: Option<project::FillGradient>,
    is_active: bool,
    cx: &App,
    on_click: F,
) -> AnyElement
where
    F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    let swatch_id = id.into();
    let border_col: Hsla = if is_active {
        cx.theme().primary
    } else {
        cx.theme().border
    };

    let inner: AnyElement = match mode {
        "none" => {
            let mut slash = div()
                .relative()
                .w(px(32.))
                .h(px(20.))
                .rounded_sm()
                .bg(ae::white())
                .border_1()
                .border_color(border_col)
                .overflow_hidden();
            for i in 0..14 {
                let x = i as f32 * 2.3;
                let y = i as f32 * 1.45;
                slash = slash.child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(3.5))
                        .h(px(2.5))
                        .bg(ae::danger()),
                );
            }
            slash.into_any_element()
        }
        "gradient" => {
            let probe = gradient.clone().unwrap_or_default();
            let mut bar = h_flex()
                .w(px(32.))
                .h(px(20.))
                .rounded_sm()
                .overflow_hidden()
                .border_1()
                .border_color(border_col);
            for i in 0..16 {
                let c = probe.sample(i as f32 / 15.0);
                bar = bar.child(div().flex_1().h_full().bg(Rgba {
                    r: c.r,
                    g: c.g,
                    b: c.b,
                    a: 1.0,
                }));
            }
            bar.into_any_element()
        }
        _ => div()
            .w(px(32.))
            .h(px(20.))
            .rounded_sm()
            .bg(Rgba {
                r: color.r,
                g: color.g,
                b: color.b,
                a: if color.a <= 0.0 { 1.0 } else { color.a },
            })
            .border_1()
            .border_color(border_col)
            .into_any_element(),
    };

    div()
        .id(swatch_id)
        .test_support()
        .cursor_pointer()
        .on_click(on_click)
        .child(inner)
        .into_any_element()
}

/// Three-mode color picker dialog / popover: None, Color, Gradient.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_three_mode_color_picker(
    key: &str,
    current_color: Color,
    panel_self: &PropertiesPanel,
    panel_entity: &Entity<PropertiesPanel>,
    state: &Entity<EditorState>,
    fill_editor: &Entity<InspectorColorPicker>,
    grad_editor: &Entity<InspectorColorPicker>,
    cx: &App,
) -> Div {
    // Explicit mode wins; otherwise infer from the committed model
    // (a stored gradient means gradient mode even after undo/switch).
    let mode = panel_self
        .color_picker_mode
        .get(key)
        .map(|s| s.as_str())
        .unwrap_or_else(|| {
            let has_gradient = state
                .read(cx)
                .selected_layer_id
                .clone()
                .and_then(|lid| state.read(cx).layer_fill_gradient(&lid, key))
                .is_some();
            if has_gradient {
                "gradient"
            } else if current_color.a <= 0.0 {
                "none"
            } else {
                "color"
            }
        });
    let grad_stop = panel_self
        .color_picker_gradient_stop
        .get(key)
        .copied()
        .unwrap_or(0);

    let k_none = key.to_string();
    let k_col = key.to_string();
    let k_grad = key.to_string();
    let k_close = key.to_string();

    let p_none = panel_entity.clone();
    let s_none = state.clone();
    let p_col = panel_entity.clone();
    let s_col = state.clone();
    let p_grad = panel_entity.clone();
    let s_grad = state.clone();
    let p_close = panel_entity.clone();

    // Mode tabs: None | Color | Gradient
    let mode_tabs = h_flex()
        .gap_1()
        .items_center()
        .justify_between()
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(
                    div()
                        .id(SharedString::from(format!("{key}_tab_none")))
                        .test_support()
                        .child(
                            Button::new(SharedString::from(format!("{key}_btn_none")))
                                .compact()
                                .selected(mode == "none")
                                .child("None")
                                .on_click(move |_, _, cx| {
                                    let k = k_none.clone();
                                    p_none.update(cx, |this, _| {
                                        this.color_picker_mode
                                            .insert(k.clone(), "none".to_string());
                                    });
                                    s_none.update(cx, |s, cx| {
                                        if let Some(lid) = s.selected_layer_id.clone() {
                                            match k.as_str() {
                                                "text_fill" => {
                                                    let _ = s.set_layer_text_color(
                                                        &lid,
                                                        Color::TRANSPARENT,
                                                    );
                                                }
                                                "text_stroke" => {
                                                    let _ = s.set_layer_text_scalar(
                                                        &lid,
                                                        "stroke_width",
                                                        0.0,
                                                    );
                                                }
                                                "solid_color" => {
                                                    let _ = s.set_layer_solid_color(
                                                        &lid,
                                                        Color::TRANSPARENT,
                                                    );
                                                }
                                                "shape_fill" => {
                                                    let _ = s.set_layer_shape_fill(
                                                        &lid,
                                                        Color::TRANSPARENT,
                                                    );
                                                }
                                                _ => {}
                                            }
                                            // None mode clears any gradient back to solid.
                                            let _ = s.set_layer_fill_gradient(&lid, &k, None);
                                            cx.notify();
                                        }
                                    });
                                }),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("{key}_tab_color")))
                        .test_support()
                        .child(
                            Button::new(SharedString::from(format!("{key}_btn_color")))
                                .compact()
                                .selected(mode == "color")
                                .child("Color")
                                .on_click(move |_, _, cx| {
                                    let k = k_col.clone();
                                    p_col.update(cx, |this, _| {
                                        this.color_picker_mode
                                            .insert(k.clone(), "color".to_string());
                                    });
                                    s_col.update(cx, |s, cx| {
                                        if let Some(lid) = s.selected_layer_id.clone() {
                                            match k.as_str() {
                                                "text_fill" => {
                                                    let _ =
                                                        s.set_layer_text_color(&lid, Color::WHITE);
                                                }
                                                "text_stroke" => {
                                                    let _ = s.set_layer_text_scalar(
                                                        &lid,
                                                        "stroke_width",
                                                        2.0,
                                                    );
                                                    let _ = s
                                                        .set_layer_stroke_color(&lid, Color::WHITE);
                                                }
                                                "solid_color" => {
                                                    let _ =
                                                        s.set_layer_solid_color(&lid, Color::WHITE);
                                                }
                                                "shape_fill" => {
                                                    let _ =
                                                        s.set_layer_shape_fill(&lid, Color::WHITE);
                                                }
                                                _ => {}
                                            }
                                            // Solid mode clears any gradient back to flat color.
                                            let _ = s.set_layer_fill_gradient(&lid, &k, None);
                                            cx.notify();
                                        }
                                    });
                                }),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("{key}_tab_gradient")))
                        .test_support()
                        .child(
                            Button::new(SharedString::from(format!("{key}_btn_gradient")))
                                .compact()
                                .selected(mode == "gradient")
                                .child("Gradient")
                                .on_click(move |_, _, cx| {
                                    let k = k_grad.clone();
                                    p_grad.update(cx, |this, _| {
                                        this.color_picker_mode
                                            .insert(k.clone(), "gradient".to_string());
                                    });
                                    s_grad.update(cx, |s, cx| {
                                        if let Some(lid) = s.selected_layer_id.clone() {
                                            // Entering gradient mode commits a real
                                            // gradient (seeded from the current solid
                                            // color so the switch is continuous).
                                            let seed = match k.as_str() {
                                                "text_fill" | "text_stroke" | "solid_color"
                                                | "shape_fill" => current_color,
                                                _ => Color::WHITE,
                                            };
                                            let seed =
                                                if seed.a <= 0.0 { Color::WHITE } else { seed };
                                            let grad = project::FillGradient::two_color(
                                                seed,
                                                Color::BLACK,
                                                90.0,
                                            );
                                            match k.as_str() {
                                                "text_fill" => {
                                                    let _ = s.set_layer_text_color(&lid, seed);
                                                    let _ = s.set_layer_fill_gradient(
                                                        &lid,
                                                        &k,
                                                        Some(grad),
                                                    );
                                                }
                                                "text_stroke" => {
                                                    let _ = s.set_layer_text_scalar(
                                                        &lid,
                                                        "stroke_width",
                                                        2.0,
                                                    );
                                                    let _ = s.set_layer_stroke_color(&lid, seed);
                                                    let _ = s.set_layer_fill_gradient(
                                                        &lid,
                                                        &k,
                                                        Some(grad),
                                                    );
                                                }
                                                "solid_color" | "shape_fill" => {
                                                    let _ = s.set_layer_fill_gradient(
                                                        &lid,
                                                        &k,
                                                        Some(grad),
                                                    );
                                                }
                                                _ => {}
                                            }
                                            cx.notify();
                                        }
                                    });
                                }),
                        ),
                ),
        )
        .child(
            div()
                .cursor_pointer()
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .hover(|s| s.bg(cx.theme().muted))
                .child("✕")
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    p_close.update(cx, |this, cx| {
                        if this.active_color_picker.as_deref() == Some(k_close.as_str()) {
                            this.active_color_picker = None;
                        }
                        cx.notify();
                    });
                }),
        );

    let content = match mode {
        "none" => v_flex()
            .gap_2()
            .p_2()
            .items_center()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("No Color / Transparent mode active"),
            )
            .into_any_element(),
        "gradient" => {
            // Model-backed N-stop editor: the layer's committed gradient is
            // the truth (panel maps only seed it on tab entry).
            let lid_opt = state.read(cx).selected_layer_id.clone();
            match lid_opt {
                Some(lid) => {
                    let gradient = state
                        .read(cx)
                        .layer_fill_gradient(&lid, key)
                        .unwrap_or_default();
                    let sel = grad_stop.min(gradient.stops.len().saturating_sub(1));
                    let angle = gradient.angle;
                    // Fill axis readout + ±15° steppers (fills aren't
                    // keyframed, so a plain commit is enough).
                    let s_ang_m = state.clone();
                    let s_ang_p = state.clone();
                    let lid_ang_m = lid.clone();
                    let lid_ang_p = lid.clone();
                    let key_ang_m = key.to_string();
                    let key_ang_p = key.to_string();
                    let angle_row = h_flex()
                        .gap_2()
                        .items_center()
                        .text_xs()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(div().text_color(cx.theme().muted_foreground).child("Angle"))
                        .child(
                            div()
                                .id(SharedString::from(format!("{key}_grad_angle_minus")))
                                .test_support()
                                .cursor_pointer()
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(cx.theme().muted)
                                .hover(|s| {
                                    s.bg(cx.theme().accent)
                                        .text_color(cx.theme().accent_foreground)
                                })
                                .child("−15°")
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    let cur = s_ang_m
                                        .read(cx)
                                        .layer_fill_gradient(&lid_ang_m, &key_ang_m)
                                        .map(|g| g.angle)
                                        .unwrap_or(90.0);
                                    s_ang_m.update(cx, |s, cx| {
                                        let _ = s.set_fill_gradient_angle(
                                            &lid_ang_m,
                                            &key_ang_m,
                                            cur - 15.0,
                                        );
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("{key}_grad_angle_value")))
                                .test_support()
                                .text_color(cx.theme().foreground)
                                .child(format!("{angle:.0}°")),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("{key}_grad_angle_plus")))
                                .test_support()
                                .cursor_pointer()
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(cx.theme().muted)
                                .hover(|s| {
                                    s.bg(cx.theme().accent)
                                        .text_color(cx.theme().accent_foreground)
                                })
                                .child("+15°")
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    let cur = s_ang_p
                                        .read(cx)
                                        .layer_fill_gradient(&lid_ang_p, &key_ang_p)
                                        .map(|g| g.angle)
                                        .unwrap_or(90.0);
                                    s_ang_p.update(cx, |s, cx| {
                                        let _ = s.set_fill_gradient_angle(
                                            &lid_ang_p,
                                            &key_ang_p,
                                            cur + 15.0,
                                        );
                                        cx.notify();
                                    });
                                }),
                        );
                    // Selected-stop editor (reference-styled, no presets;
                    // commits through the gradient-stop editor entity).
                    let stop_color = gradient
                        .stops
                        .get(sel)
                        .map(|s| s.color)
                        .unwrap_or(Color::WHITE);
                    let wheel = div()
                        .id(SharedString::from(format!("{key}_grad_wheel")))
                        .test_support()
                        .child(crate::color_editor::render_color_editor(
                            grad_editor,
                            &format!("{key}_grad_stop"),
                            stop_color,
                            panel_entity,
                            cx,
                        ));
                    v_flex()
                        .gap_2()
                        .p_1()
                        .child(angle_row)
                        .child(crate::widgets::fill_gradient_editor(
                            crate::widgets::FillGradientEditorArgs {
                                state: state,
                                panel: panel_entity,
                                layer_id: &lid,
                                key: key,
                                gradient: &gradient,
                                sel: sel,
                                stop_color_editor: wheel.into_any_element(),
                                cx: cx,
                            },
                        ))
                        .into_any_element()
                }
                None => v_flex()
                    .gap_2()
                    .p_2()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Select a layer to edit its gradient"),
                    )
                    .into_any_element(),
            }
        }
        _ => {
            // Solid Color mode: reference-styled editor (SV field,
            // sliders, numeric fields, hex, NEW/ORIG) with zero presets.
            crate::color_editor::render_color_editor(
                fill_editor,
                key,
                current_color,
                panel_entity,
                cx,
            )
        }
    };

    v_flex()
        .gap_1p5()
        .p_2()
        .rounded_md()
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .child(mode_tabs)
        .child(content)
}

/// Keyframe controls widget for the Properties Panel inspector:
/// - Stopwatch toggle (enables/disables keyframing)
/// - When animated:
///   - ◂ Jump to previous keyframe
///   - ◆ Add or remove keyframe at the current playhead timecode
///   - ▸ Jump to next keyframe
fn property_keyframe_controls(
    state: &Entity<EditorState>,
    layer_id: &str,
    prop_path: &'static str,
    animated: bool,
    cx: &App,
) -> AnyElement {
    let editor = state.clone();
    let layer_id_str = layer_id.to_string();
    let (has_kf_at_playhead, has_prev_kf, has_next_kf) = {
        let s = state.read(cx);
        let current_tc = s.current_timecode();
        if let Some(comp) = s.active_composition() {
            if let Some(layer) = comp.get_layer(layer_id) {
                match prop_path {
                    "transform.anchor_point" => (
                        layer.transform.anchor_point.has_keyframe_at(&current_tc),
                        layer
                            .transform
                            .anchor_point
                            .previous_keyframe_time(&current_tc)
                            .is_some(),
                        layer
                            .transform
                            .anchor_point
                            .next_keyframe_time(&current_tc)
                            .is_some(),
                    ),
                    "transform.position" => (
                        layer.transform.position.has_keyframe_at(&current_tc),
                        layer
                            .transform
                            .position
                            .previous_keyframe_time(&current_tc)
                            .is_some(),
                        layer
                            .transform
                            .position
                            .next_keyframe_time(&current_tc)
                            .is_some(),
                    ),
                    "transform.scale" => (
                        layer.transform.scale.has_keyframe_at(&current_tc),
                        layer
                            .transform
                            .scale
                            .previous_keyframe_time(&current_tc)
                            .is_some(),
                        layer
                            .transform
                            .scale
                            .next_keyframe_time(&current_tc)
                            .is_some(),
                    ),
                    "transform.rotation" => (
                        layer.transform.rotation.has_keyframe_at(&current_tc),
                        layer
                            .transform
                            .rotation
                            .previous_keyframe_time(&current_tc)
                            .is_some(),
                        layer
                            .transform
                            .rotation
                            .next_keyframe_time(&current_tc)
                            .is_some(),
                    ),
                    "opacity" => (
                        layer.opacity.has_keyframe_at(&current_tc),
                        layer.opacity.previous_keyframe_time(&current_tc).is_some(),
                        layer.opacity.next_keyframe_time(&current_tc).is_some(),
                    ),
                    "text.font_size" => {
                        if let LayerSource::Text { ref font_size, .. } = layer.source {
                            (
                                font_size.has_keyframe_at(&current_tc),
                                font_size.previous_keyframe_time(&current_tc).is_some(),
                                font_size.next_keyframe_time(&current_tc).is_some(),
                            )
                        } else {
                            (false, false, false)
                        }
                    }
                    "text.fill_color" => {
                        if let LayerSource::Text { ref fill_color, .. } = layer.source {
                            (
                                fill_color.has_keyframe_at(&current_tc),
                                fill_color.previous_keyframe_time(&current_tc).is_some(),
                                fill_color.next_keyframe_time(&current_tc).is_some(),
                            )
                        } else {
                            (false, false, false)
                        }
                    }
                    "text.tracking"
                    | "text.leading"
                    | "text.stroke_width"
                    | "text.baseline_shift"
                    | "text.box_width" => {
                        let prop = if let LayerSource::Text {
                            ref tracking,
                            ref leading,
                            ref stroke_width,
                            ref baseline_shift,
                            ref box_width,
                            ..
                        } = layer.source
                        {
                            match prop_path {
                                "text.tracking" => Some(tracking),
                                "text.leading" => Some(leading),
                                "text.stroke_width" => Some(stroke_width),
                                "text.baseline_shift" => Some(baseline_shift),
                                _ => Some(box_width),
                            }
                        } else {
                            None
                        };
                        match prop {
                            Some(p) => (
                                p.has_keyframe_at(&current_tc),
                                p.previous_keyframe_time(&current_tc).is_some(),
                                p.next_keyframe_time(&current_tc).is_some(),
                            ),
                            None => (false, false, false),
                        }
                    }
                    "shape.rect_width" => {
                        if let LayerSource::Shape {
                            shape_type: project::ShapeType::Rectangle { ref width, .. },
                        } = layer.source
                        {
                            (
                                width.has_keyframe_at(&current_tc),
                                width.previous_keyframe_time(&current_tc).is_some(),
                                width.next_keyframe_time(&current_tc).is_some(),
                            )
                        } else {
                            (false, false, false)
                        }
                    }
                    "shape.rect_height" => {
                        if let LayerSource::Shape {
                            shape_type: project::ShapeType::Rectangle { ref height, .. },
                        } = layer.source
                        {
                            (
                                height.has_keyframe_at(&current_tc),
                                height.previous_keyframe_time(&current_tc).is_some(),
                                height.next_keyframe_time(&current_tc).is_some(),
                            )
                        } else {
                            (false, false, false)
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
                            (
                                corner_radius.has_keyframe_at(&current_tc),
                                corner_radius.previous_keyframe_time(&current_tc).is_some(),
                                corner_radius.next_keyframe_time(&current_tc).is_some(),
                            )
                        } else {
                            (false, false, false)
                        }
                    }
                    "shape.ellipse_rx" => {
                        if let LayerSource::Shape {
                            shape_type: project::ShapeType::Ellipse { ref radius_x, .. },
                        } = layer.source
                        {
                            (
                                radius_x.has_keyframe_at(&current_tc),
                                radius_x.previous_keyframe_time(&current_tc).is_some(),
                                radius_x.next_keyframe_time(&current_tc).is_some(),
                            )
                        } else {
                            (false, false, false)
                        }
                    }
                    "shape.ellipse_ry" => {
                        if let LayerSource::Shape {
                            shape_type: project::ShapeType::Ellipse { ref radius_y, .. },
                        } = layer.source
                        {
                            (
                                radius_y.has_keyframe_at(&current_tc),
                                radius_y.previous_keyframe_time(&current_tc).is_some(),
                                radius_y.next_keyframe_time(&current_tc).is_some(),
                            )
                        } else {
                            (false, false, false)
                        }
                    }
                    "shape.dash" | "shape.dash_gap" | "shape.dash_offset" => {
                        let prop = match (&layer.source, prop_path) {
                            (
                                LayerSource::Shape {
                                    shape_type: project::ShapeType::Rectangle { dash, .. },
                                },
                                "shape.dash",
                            )
                            | (
                                LayerSource::Shape {
                                    shape_type: project::ShapeType::Ellipse { dash, .. },
                                },
                                "shape.dash",
                            )
                            | (
                                LayerSource::Shape {
                                    shape_type: project::ShapeType::Path { dash, .. },
                                },
                                "shape.dash",
                            ) => Some(dash),
                            (
                                LayerSource::Shape {
                                    shape_type: project::ShapeType::Rectangle { dash_gap, .. },
                                },
                                "shape.dash_gap",
                            )
                            | (
                                LayerSource::Shape {
                                    shape_type: project::ShapeType::Ellipse { dash_gap, .. },
                                },
                                "shape.dash_gap",
                            )
                            | (
                                LayerSource::Shape {
                                    shape_type: project::ShapeType::Path { dash_gap, .. },
                                },
                                "shape.dash_gap",
                            ) => Some(dash_gap),
                            (
                                LayerSource::Shape {
                                    shape_type: project::ShapeType::Rectangle { dash_offset, .. },
                                },
                                "shape.dash_offset",
                            )
                            | (
                                LayerSource::Shape {
                                    shape_type: project::ShapeType::Ellipse { dash_offset, .. },
                                },
                                "shape.dash_offset",
                            )
                            | (
                                LayerSource::Shape {
                                    shape_type: project::ShapeType::Path { dash_offset, .. },
                                },
                                "shape.dash_offset",
                            ) => Some(dash_offset),
                            _ => None,
                        };
                        match prop {
                            Some(p) => (
                                p.has_keyframe_at(&current_tc),
                                p.previous_keyframe_time(&current_tc).is_some(),
                                p.next_keyframe_time(&current_tc).is_some(),
                            ),
                            None => (false, false, false),
                        }
                    }
                    "shape.stroke_width" => {
                        let prop = match &layer.source {
                            LayerSource::Shape {
                                shape_type: project::ShapeType::Rectangle { stroke_width, .. },
                            }
                            | LayerSource::Shape {
                                shape_type: project::ShapeType::Ellipse { stroke_width, .. },
                            }
                            | LayerSource::Shape {
                                shape_type: project::ShapeType::Path { stroke_width, .. },
                            } => Some(stroke_width),
                            _ => None,
                        };
                        match prop {
                            Some(p) => (
                                p.has_keyframe_at(&current_tc),
                                p.previous_keyframe_time(&current_tc).is_some(),
                                p.next_keyframe_time(&current_tc).is_some(),
                            ),
                            None => (false, false, false),
                        }
                    }
                    "text.stroke_color" => {
                        if let LayerSource::Text {
                            ref stroke_color, ..
                        } = layer.source
                        {
                            (
                                stroke_color.has_keyframe_at(&current_tc),
                                stroke_color.previous_keyframe_time(&current_tc).is_some(),
                                stroke_color.next_keyframe_time(&current_tc).is_some(),
                            )
                        } else {
                            (false, false, false)
                        }
                    }
                    "solid.color" => {
                        if let LayerSource::Solid { ref color, .. } = layer.source {
                            (
                                color.has_keyframe_at(&current_tc),
                                color.previous_keyframe_time(&current_tc).is_some(),
                                color.next_keyframe_time(&current_tc).is_some(),
                            )
                        } else {
                            (false, false, false)
                        }
                    }
                    "shape.fill" => {
                        if let LayerSource::Shape { ref shape_type } = layer.source {
                            let fill = match shape_type {
                                project::ShapeType::Rectangle { ref fill, .. }
                                | project::ShapeType::Ellipse { ref fill, .. }
                                | project::ShapeType::Path { ref fill, .. } => fill,
                            };
                            (
                                fill.has_keyframe_at(&current_tc),
                                fill.previous_keyframe_time(&current_tc).is_some(),
                                fill.next_keyframe_time(&current_tc).is_some(),
                            )
                        } else {
                            (false, false, false)
                        }
                    }
                    "solid.gradient" => {
                        if let LayerSource::Solid {
                            fill_gradient: Some(p),
                            ..
                        } = &layer.source
                        {
                            (
                                p.has_keyframe_at(&current_tc),
                                p.previous_keyframe_time(&current_tc).is_some(),
                                p.next_keyframe_time(&current_tc).is_some(),
                            )
                        } else {
                            (false, false, false)
                        }
                    }
                    "shape.gradient" => {
                        if let LayerSource::Shape { ref shape_type } = layer.source {
                            let slot = match shape_type {
                                project::ShapeType::Rectangle {
                                    ref fill_gradient, ..
                                }
                                | project::ShapeType::Ellipse {
                                    ref fill_gradient, ..
                                }
                                | project::ShapeType::Path {
                                    ref fill_gradient, ..
                                } => fill_gradient,
                            };
                            match slot {
                                Some(p) => (
                                    p.has_keyframe_at(&current_tc),
                                    p.previous_keyframe_time(&current_tc).is_some(),
                                    p.next_keyframe_time(&current_tc).is_some(),
                                ),
                                None => (false, false, false),
                            }
                        } else {
                            (false, false, false)
                        }
                    }
                    "text.fill_gradient" => {
                        if let LayerSource::Text {
                            fill_gradient: Some(p),
                            ..
                        } = &layer.source
                        {
                            (
                                p.has_keyframe_at(&current_tc),
                                p.previous_keyframe_time(&current_tc).is_some(),
                                p.next_keyframe_time(&current_tc).is_some(),
                            )
                        } else {
                            (false, false, false)
                        }
                    }
                    "text.stroke_gradient" => {
                        if let LayerSource::Text {
                            stroke_gradient: Some(p),
                            ..
                        } = &layer.source
                        {
                            (
                                p.has_keyframe_at(&current_tc),
                                p.previous_keyframe_time(&current_tc).is_some(),
                                p.next_keyframe_time(&current_tc).is_some(),
                            )
                        } else {
                            (false, false, false)
                        }
                    }
                    _ => {
                        if let Some(rest) = prop_path.strip_prefix("effect:") {
                            let parts: Vec<&str> = rest.splitn(2, ':').collect();
                            if parts.len() == 2 {
                                let fx_id = parts[0];
                                let param_name = parts[1];
                                if let Some(fx) = layer.get_effect(fx_id) {
                                    if let Some(prop) = fx.get_param_property(param_name) {
                                        (
                                            prop.has_keyframe_at(&current_tc),
                                            prop.previous_keyframe_time(&current_tc).is_some(),
                                            prop.next_keyframe_time(&current_tc).is_some(),
                                        )
                                    } else if let Some(prop) = fx.get_color_property(param_name) {
                                        (
                                            prop.has_keyframe_at(&current_tc),
                                            prop.previous_keyframe_time(&current_tc).is_some(),
                                            prop.next_keyframe_time(&current_tc).is_some(),
                                        )
                                    } else if let Some(prop) = fx.get_bool_property(param_name) {
                                        (
                                            prop.has_keyframe_at(&current_tc),
                                            prop.previous_keyframe_time(&current_tc).is_some(),
                                            prop.next_keyframe_time(&current_tc).is_some(),
                                        )
                                    } else {
                                        (false, false, false)
                                    }
                                } else {
                                    (false, false, false)
                                }
                            } else {
                                (false, false, false)
                            }
                        } else {
                            (false, false, false)
                        }
                    }
                }
            } else {
                (false, false, false)
            }
        } else {
            (false, false, false)
        }
    };

    let s_toggle = editor.clone();
    let s_prev = editor.clone();
    let s_kf = editor.clone();
    let s_next = editor.clone();
    let lid1 = layer_id_str.clone();
    let lid2 = layer_id_str.clone();
    let lid3 = layer_id_str.clone();
    let lid4 = layer_id_str.clone();

    let stopwatch_btn = div()
        .id(SharedString::from(format!(
            "property_stopwatch_{layer_id}_{prop_path}"
        )))
        .test_support()
        .cursor_pointer()
        .p_0p5()
        .rounded_sm()
        .text_color(if animated {
            cx.theme().primary
        } else {
            cx.theme().muted_foreground
        })
        .hover(|s| s.bg(cx.theme().muted))
        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
            s_toggle.update(cx, |s, cx| {
                s.toggle_layer_property_animation(&lid1, prop_path);
                cx.notify();
            });
        })
        .child(icon_box(IconName::Timer));

    let has_modifier = state
        .read(cx)
        .get_layer_modifier_graph(layer_id, prop_path)
        .is_some();
    // Always offer the entry point: opening the editor binds an identity
    // modifier graph (empty graph = passthrough), so sculpting can begin
    // from any stopwatch row.
    let modifier_btn = {
        let s_mg = editor.clone();
        let lid_mg = layer_id_str.clone();
        let p_mg = prop_path.to_string();
        Some(
            div()
                .id(SharedString::from(format!(
                    "property_modifier_graph_{layer_id}_{prop_path}"
                )))
                .test_support()
                .cursor_pointer()
                .p_0p5()
                .rounded_sm()
                .text_color(ae::haze())
                .hover(|s| s.bg(rgba(0x9a9aa220)))
                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                    crate::modifier_graph_view::open_modifier_graph_window(
                        s_mg.clone(),
                        lid_mg.clone(),
                        p_mg.clone(),
                        window,
                        cx,
                    );
                })
                .child(icon_box(if has_modifier {
                    IconName::Workflow
                } else {
                    IconName::Plus
                })),
        )
    };

    // Prev/next arrows are only shown when there is actually a keyframe to
    // jump to; the old always-on dimmed arrows were visual noise in every row.
    let prev_btn = has_prev_kf.then(|| {
        div()
            .cursor_pointer()
            .px_0p5()
            .text_xs()
            .text_color(cx.theme().foreground)
            .hover(|s| s.bg(cx.theme().muted))
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                s_prev.update(cx, |s, cx| {
                    s.seek_previous_keyframe(&lid2, prop_path);
                    cx.notify();
                });
            })
            .child("◂")
    });
    let next_btn = has_next_kf.then(|| {
        div()
            .cursor_pointer()
            .px_0p5()
            .text_xs()
            .text_color(cx.theme().foreground)
            .hover(|s| s.bg(cx.theme().muted))
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                s_next.update(cx, |s, cx| {
                    s.seek_next_keyframe(&lid4, prop_path);
                    cx.notify();
                });
            })
            .child("▸")
    });

    h_flex()
        .gap_0p5()
        .items_center()
        .child(stopwatch_btn)
        .children(modifier_btn)
        .children(prev_btn)
        .child(
            div()
                .id(SharedString::from(format!(
                    "property_kf_{layer_id}_{prop_path}"
                )))
                .test_support()
                .cursor_pointer()
                .px_0p5()
                .text_xs()
                .text_color(if has_kf_at_playhead {
                    ae::amber().into()
                } else {
                    cx.theme().muted_foreground
                })
                .hover(|s| s.text_color(ae::white()))
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    s_kf.update(cx, |s, cx| {
                        s.toggle_layer_keyframe_at_current_time(&lid3, prop_path);
                        cx.notify();
                    });
                })
                .child("◆"),
        )
        .children(next_btn)
        .into_any_element()
}

fn property_stopwatch(
    state: &Entity<EditorState>,
    layer_id: &str,
    property: &'static str,
    animated: bool,
    cx: &App,
) -> AnyElement {
    property_keyframe_controls(state, layer_id, property, animated, cx)
}

pub(crate) fn effect_param_keyframe_controls(
    state: &Entity<EditorState>,
    layer_id: &str,
    eff_id: &str,
    param_name: &str,
    animated: bool,
    cx: &App,
) -> AnyElement {
    let editor = state.clone();
    let layer_id_str = layer_id.to_string();
    let prop_path = format!("effect:{eff_id}:{param_name}");
    let (has_kf_at_playhead, has_prev_kf, has_next_kf) = {
        let s = state.read(cx);
        let current_tc = s.current_timecode();
        if let Some(comp) = s.active_composition() {
            if let Some(layer) = comp.get_layer(layer_id) {
                if let Some(fx) = layer.get_effect(eff_id) {
                    if let Some(prop) = fx.get_param_property(param_name) {
                        (
                            prop.has_keyframe_at(&current_tc),
                            prop.previous_keyframe_time(&current_tc).is_some(),
                            prop.next_keyframe_time(&current_tc).is_some(),
                        )
                    } else if let Some(prop) = fx.get_color_property(param_name) {
                        (
                            prop.has_keyframe_at(&current_tc),
                            prop.previous_keyframe_time(&current_tc).is_some(),
                            prop.next_keyframe_time(&current_tc).is_some(),
                        )
                    } else if let Some(prop) = fx.get_bool_property(param_name) {
                        (
                            prop.has_keyframe_at(&current_tc),
                            prop.previous_keyframe_time(&current_tc).is_some(),
                            prop.next_keyframe_time(&current_tc).is_some(),
                        )
                    } else {
                        (false, false, false)
                    }
                } else {
                    (false, false, false)
                }
            } else {
                (false, false, false)
            }
        } else {
            (false, false, false)
        }
    };

    let s_toggle = editor.clone();
    let s_prev = editor.clone();
    let s_kf = editor.clone();
    let s_next = editor.clone();
    let lid1 = layer_id_str.clone();
    let lid2 = layer_id_str.clone();
    let lid3 = layer_id_str.clone();
    let lid4 = layer_id_str.clone();
    let p1 = prop_path.clone();
    let p2 = prop_path.clone();
    let p3 = prop_path.clone();
    let p4 = prop_path.clone();

    let stopwatch_btn = div()
        .id(SharedString::from(format!(
            "property_stopwatch_{layer_id}_{eff_id}_{param_name}"
        )))
        .test_support()
        .cursor_pointer()
        .p_0p5()
        .rounded_sm()
        .text_color(if animated {
            cx.theme().primary
        } else {
            cx.theme().muted_foreground
        })
        .hover(|s| s.bg(cx.theme().muted))
        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
            s_toggle.update(cx, |s, cx| {
                s.toggle_layer_property_animation(&lid1, &p1);
                cx.notify();
            });
        })
        .child(icon_box(IconName::Timer));

    let has_modifier = state
        .read(cx)
        .get_layer_modifier_graph(layer_id, &prop_path)
        .is_some();
    let modifier_btn = {
        let s_mg = editor.clone();
        let lid_mg = layer_id_str.clone();
        let p_mg = prop_path.clone();
        Some(
            div()
                .id(SharedString::from(format!(
                    "property_modifier_graph_{layer_id}_{eff_id}_{param_name}"
                )))
                .test_support()
                .cursor_pointer()
                .p_0p5()
                .rounded_sm()
                .text_color(ae::haze())
                .hover(|s| s.bg(rgba(0x9a9aa220)))
                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                    crate::modifier_graph_view::open_modifier_graph_window(
                        s_mg.clone(),
                        lid_mg.clone(),
                        p_mg.clone(),
                        window,
                        cx,
                    );
                })
                .child(icon_box(if has_modifier {
                    IconName::Workflow
                } else {
                    IconName::Plus
                })),
        )
    };

    h_flex()
        .gap_0p5()
        .items_center()
        .child(stopwatch_btn)
        .children(modifier_btn)
        .child(
            div()
                .cursor_pointer()
                .px_0p5()
                .text_xs()
                .text_color(if has_prev_kf {
                    cx.theme().foreground
                } else {
                    cx.theme().muted_foreground.opacity(0.3)
                })
                .hover(|s| s.bg(cx.theme().muted))
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    if has_prev_kf {
                        s_prev.update(cx, |s, cx| {
                            s.seek_previous_keyframe(&lid2, &p2);
                            cx.notify();
                        });
                    }
                })
                .child("◂"),
        )
        .child(
            div()
                .id(SharedString::from(format!(
                    "property_kf_{layer_id}_{eff_id}_{param_name}"
                )))
                .test_support()
                .cursor_pointer()
                .px_0p5()
                .text_xs()
                .text_color(if has_kf_at_playhead {
                    ae::amber().into()
                } else {
                    cx.theme().muted_foreground
                })
                .hover(|s| s.text_color(ae::white()))
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    s_kf.update(cx, |s, cx| {
                        s.toggle_layer_keyframe_at_current_time(&lid3, &p3);
                        cx.notify();
                    });
                })
                .child("◆"),
        )
        .child(
            div()
                .cursor_pointer()
                .px_0p5()
                .text_xs()
                .text_color(if has_next_kf {
                    cx.theme().foreground
                } else {
                    cx.theme().muted_foreground.opacity(0.3)
                })
                .hover(|s| s.bg(cx.theme().muted))
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    if has_next_kf {
                        s_next.update(cx, |s, cx| {
                            s.seek_next_keyframe(&lid4, &p4);
                            cx.notify();
                        });
                    }
                })
                .child("▸"),
        )
        .into_any_element()
}

/// Compact color-swatch row for effect color fields (`color_a` / `color_b`
/// / `color`): preset swatches + current hex. Used by checker, gradient,
/// and outline arms (no extra ColorPicker plumbing).
/// Color field names of one effect for wheel-picker creation (legacy
/// color slots + stock generator slots). Mirrors the fx_swatch_row call
/// sites so every color param gets a wheel, not just presets.
fn fx_color_fields(effect: &project::Effect) -> Vec<&'static str> {
    match &effect.effect_type {
        EffectType::Tint { .. } => vec!["map_black", "map_white"],
        EffectType::DropShadow { .. } => vec!["color"],
        EffectType::ChromaKey { .. } => vec!["key_color"],
        EffectType::SwapColor { .. } => vec!["from_color", "to_color"],
        EffectType::Checkerboard { .. } => vec!["color_a", "color_b"],
        EffectType::GradientRamp { .. } => vec!["color_a", "color_b"],
        EffectType::TextOutline { .. } => vec!["color"],
        EffectType::CelShading { .. } => vec!["highlight_tint", "shadow_tint"],
        EffectType::InnerGlow { .. }
        | EffectType::OuterGlow { .. }
        | EffectType::RimLight { .. } => vec!["color"],
        _ => effect.color_slots(),
    }
}

/// Modifier-graph entry pill for an effect color field (3D/4D values: the
/// graph fans over R/G/B/A). Rendered on effect color rows; non-effect
/// callers (null-layer gizmo tint) draw nothing and stay unique ids.
pub(crate) fn fx_color_modify_pill(
    state: &Entity<EditorState>,
    layer_id: &str,
    eff_id: &str,
    field: &str,
    cx: &App,
) -> Option<AnyElement> {
    let has_effect = state
        .read(cx)
        .active_composition()
        .and_then(|c| c.get_layer(layer_id))
        .and_then(|l| l.get_effect(eff_id))
        .is_some();
    if !has_effect {
        return None;
    }
    let st_mg = state.clone();
    let lid_mg = layer_id.to_string();
    let mg_path = format!("effect:{eff_id}:{field}");
    let has_modifier = state
        .read(cx)
        .get_layer_modifier_graph(layer_id, &mg_path)
        .is_some();
    Some(
        div()
            .id(SharedString::from(format!(
                "fx_modifier_graph_{field}_{eff_id}"
            )))
            .test_support()
            .cursor_pointer()
            .p_0p5()
            .rounded_sm()
            .text_color(if has_modifier {
                cx.theme().accent_foreground
            } else {
                cx.theme().muted_foreground
            })
            .hover(|s| s.bg(cx.theme().muted))
            .child(icon_box(if has_modifier {
                IconName::Workflow
            } else {
                IconName::Plus
            }))
            .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                crate::modifier_graph_view::open_modifier_graph_window(
                    st_mg.clone(),
                    lid_mg.clone(),
                    mg_path.clone(),
                    window,
                    cx,
                );
            })
            .into_any_element(),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn fx_swatch_row(
    state: &Entity<EditorState>,
    layer_id: &str,
    eff_id: &str,
    field: &str,
    label: &str,
    current: Color,
    wheel: Option<&Entity<InspectorColorPicker>>,
    panel: &Entity<PropertiesPanel>,
    cx: &App,
) -> AnyElement {
    let cur_hex = format!(
        "#{:02X}{:02X}{:02X}",
        (current.r * 255.0).round() as u8,
        (current.g * 255.0).round() as u8,
        (current.b * 255.0).round() as u8
    );
    // Expandable reference-styled editor (no presets): the toggle keeps the
    // stable `fx_wheel_btn_` id; the editor renders below when open.
    let mut stack = v_flex().gap_1p5();
    stack = stack.child(
        h_flex()
            .items_center()
            .justify_between()
            .text_xs()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(label.to_string()),
                    )
                    .child(
                        div()
                            .w(px(20.))
                            .h(px(14.))
                            .rounded_sm()
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(Rgba {
                                r: current.r,
                                g: current.g,
                                b: current.b,
                                a: 1.0,
                            }),
                    )
                    .child(div().text_color(cx.theme().foreground).child(cur_hex)),
            )
            .child(
                h_flex()
                    .gap_0p5()
                    .children(fx_color_modify_pill(state, layer_id, eff_id, field, cx))
                    .child(match wheel {
                        Some(picker) => {
                            let ed = picker.clone();
                            let open = picker.read(cx).expanded;
                            div()
                                .id(SharedString::from(format!("fx_wheel_btn_{field}_{eff_id}")))
                                .test_support()
                                .px_1()
                                .py_0p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_xs()
                                .text_color(if open {
                                    cx.theme().accent_foreground
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .bg(if open {
                                    cx.theme().accent
                                } else {
                                    cx.theme().muted
                                })
                                .child(if open { "Close" } else { "Edit" })
                                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                    ed.update(cx, |this, cx| {
                                        this.set_expanded(!open, current);
                                        cx.notify();
                                    });
                                    if !open {
                                        InspectorColorPicker::sync_inputs(&ed, None, window, cx);
                                    }
                                })
                                .into_any_element()
                        }
                        None => div().into_any_element(),
                    }),
            ),
    );
    if let Some(picker) = wheel {
        if picker.read(cx).expanded {
            stack = stack.child(crate::color_editor::render_color_editor(
                picker,
                &format!("fx_{field}_{eff_id}"),
                current,
                panel,
                cx,
            ));
        }
    }
    stack.into_any_element()
}

/// Toolbar tool settings (Properties > Tool Settings): defaults that new
/// layers are created with, so tools behave consistently across the app.
/// Pure preset chips/swatches — no steppers anywhere.
fn render_tool_settings(
    state: &Entity<EditorState>,
    window: &mut Window,
    panel: &Entity<PropertiesPanel>,
    cx: &mut App,
) -> AnyElement {
    let (tool, font_size, text_color, shape_fill, solid_color, rotate_step, path_mode, path_width) = {
        let s = state.read(cx);
        (
            s.active_tool,
            s.tool_font_size,
            s.tool_text_color,
            s.tool_shape_fill,
            s.tool_solid_color,
            s.tool_rotate_step,
            s.tool_path_mode,
            s.tool_path_width,
        )
    };
    let (tool_name, tool_icon) = match tool {
        EditorTool::Move => ("Move", IconName::Move),
        EditorTool::Hand => ("Hand", IconName::Hand),
        EditorTool::Rotate => ("Rotate", IconName::RotateCw),
        EditorTool::Pen => ("Pen", IconName::Pen),
        EditorTool::Text => ("Text", IconName::Type),
        EditorTool::ShapeRect => ("Rectangle", IconName::Square),
        EditorTool::ShapeEllipse => ("Ellipse", IconName::Circle),
        EditorTool::ShapeTriangle => ("Triangle", IconName::Triangle),
        EditorTool::ShapePolygon => ("Polygon", IconName::Hexagon),
        EditorTool::ShapeStar => ("Star", IconName::Star),
    };
    // Option chip (selectable value).
    let chip = |id: String, label: String, selected: bool, cx: &App| {
        div()
            .id(SharedString::from(id))
            .test_support()
            .cursor_pointer()
            .px_1p5()
            .py_0p5()
            .rounded_sm()
            .bg(if selected {
                cx.theme().primary
            } else {
                cx.theme().muted
            })
            .text_color(if selected {
                cx.theme().primary_foreground
            } else {
                cx.theme().foreground
            })
            .hover(|s| {
                s.bg(cx.theme().accent)
                    .text_color(cx.theme().accent_foreground)
            })
            .text_xs()
            .child(label)
    };
    // Color swatch (current value ring + presets live with the caller).
    let swatch = |id: String, col: Color, selected: bool, cx: &App| {
        div()
            .id(SharedString::from(id))
            .test_support()
            .cursor_pointer()
            .w(px(14.))
            .h(px(14.))
            .rounded_sm()
            .bg(Rgba {
                r: col.r,
                g: col.g,
                b: col.b,
                a: 1.0,
            })
            .border_1()
            .border_color(if selected {
                cx.theme().primary
            } else {
                cx.theme().border
            })
    };
    let palette: [(&str, Color); 8] = [
        ("#FFFFFF", Color::WHITE),
        ("#121316", Color::from_hex("#121316").unwrap()),
        ("#EF4444", Color::from_hex("#EF4444").unwrap()),
        ("#10B981", Color::from_hex("#10B981").unwrap()),
        ("#3B82F6", Color::from_hex("#3B82F6").unwrap()),
        ("#8B5CF6", Color::from_hex("#8B5CF6").unwrap()),
        ("#F59E0B", Color::from_hex("#F59E0B").unwrap()),
        ("#06B6D4", Color::from_hex("#06B6D4").unwrap()),
    ];
    let same_color = |a: Color, b: Color| {
        (a.r - b.r).abs() < 0.01 && (a.g - b.g).abs() < 0.01 && (a.b - b.b).abs() < 0.01
    };

    // Every tool-color menu gets a full picker, not just preset chips.
    let tool_picker = |key: &'static str, slot: &'static str, window: &mut Window, cx: &mut App| {
        let st = state.clone();
        window.use_keyed_state(SharedString::from(key), cx, move |window, cx| {
            let st = st.clone();
            InspectorColorPicker::new(window, cx, Some(st.clone()), move |color, cx| {
                st.update(cx, |s, cx| {
                    match slot {
                        "text" => s.tool_text_color = color,
                        "shape" => s.tool_shape_fill = color,
                        _ => s.tool_solid_color = color,
                    }
                    cx.notify();
                });
            })
        })
    };
    let text_picker = tool_picker("tool_text_color_picker", "text", window, cx);
    let shape_picker = tool_picker("tool_shape_fill_picker", "shape", window, cx);
    let solid_picker = tool_picker("tool_solid_color_picker", "solid", window, cx);
    let picker_button =
        |picker: &Entity<InspectorColorPicker>, current: Color, id: &'static str, cx: &mut App| {
            let open = picker.read(cx).expanded;
            let ed = picker.clone();
            div()
                .id(SharedString::from(format!("{id}_picker_btn")))
                .test_support()
                .cursor_pointer()
                .px_2()
                .py_0p5()
                .rounded_sm()
                .text_xs()
                .text_color(if open {
                    cx.theme().accent_foreground
                } else {
                    cx.theme().muted_foreground
                })
                .bg(if open {
                    cx.theme().accent
                } else {
                    cx.theme().muted
                })
                .hover(|s| s.bg(ae::hover()))
                .on_mouse_down(
                    MouseButton::Left,
                    move |_event, window: &mut Window, cx: &mut App| {
                        let was_open = ed.read(cx).expanded;
                        ed.update(cx, |this, cx| {
                            this.set_expanded(!was_open, current);
                            cx.notify();
                        });
                        if !was_open {
                            InspectorColorPicker::sync_inputs(&ed, None, window, cx);
                        }
                    },
                )
                .child(if open { "Close Picker" } else { "Custom..." })
                .into_any_element()
        };

    let mut body = v_flex().gap_2();
    match tool {
        EditorTool::Text => {
            let mut sizes = h_flex().gap_1().items_center().flex_wrap();
            for sz in [24.0f32, 36.0, 48.0, 72.0, 96.0] {
                let s_sz = state.clone();
                let sel = (font_size - sz).abs() < 0.5;
                sizes = sizes.child(
                    chip(
                        format!("tool_font_size_{sz:.0}"),
                        format!("{sz:.0}"),
                        sel,
                        cx,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        move |_event, _window, cx| {
                            s_sz.update(cx, |s, cx| {
                                s.tool_font_size = sz;
                                cx.notify();
                            });
                        },
                    ),
                );
            }
            let mut cols = h_flex().gap_1().items_center().flex_wrap();
            for (hex_str, col_val) in palette {
                let s_c = state.clone();
                let sel = same_color(text_color, col_val);
                cols =
                    cols.child(
                        swatch(format!("tool_text_color_{hex_str}"), col_val, sel, cx)
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_c.update(cx, |s, cx| {
                                    s.tool_text_color = col_val;
                                    cx.notify();
                                });
                            }),
                    );
            }
            body = body
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Default size for new text"),
                )
                .child(sizes)
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Default color for new text"),
                )
                .child(cols)
                .child(picker_button(
                    &text_picker,
                    text_color,
                    "tool_text_color",
                    cx,
                ));
            if text_picker.read(cx).expanded {
                body = body.child(crate::color_editor::render_color_editor(
                    &text_picker,
                    "tool_text_color",
                    text_color,
                    panel,
                    cx,
                ));
            }
            body = body.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Font family follows your system default; pick any installed family in the Text section below."),
                );
        }
        tool if tool.is_shape_tool() => {
            let mut cols = h_flex().gap_1().items_center().flex_wrap();
            for (hex_str, col_val) in palette {
                let s_c = state.clone();
                let sel = same_color(shape_fill, col_val);
                cols =
                    cols.child(
                        swatch(format!("tool_shape_fill_{hex_str}"), col_val, sel, cx)
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_c.update(cx, |s, cx| {
                                    s.tool_shape_fill = col_val;
                                    cx.notify();
                                });
                            }),
                    );
            }
            body = body
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Default fill for new shapes"),
                )
                .child(cols)
                .child(picker_button(
                    &shape_picker,
                    shape_fill,
                    "tool_shape_fill",
                    cx,
                ));
            if shape_picker.read(cx).expanded {
                body = body.child(crate::color_editor::render_color_editor(
                    &shape_picker,
                    "tool_shape_fill",
                    shape_fill,
                    panel,
                    cx,
                ));
            }
            body = body.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Click the canvas to place at the cursor, or + in the toolbar for viewport center."),
                );
        }
        EditorTool::Rotate => {
            let mut steps = h_flex().gap_1().items_center().flex_wrap();
            for st in [1.0f32, 5.0, 15.0, 45.0] {
                let s_s = state.clone();
                let sel = (rotate_step - st).abs() < 1e-4;
                steps = steps.child(
                    chip(
                        format!("tool_rotate_step_{st:.0}"),
                        format!("{st:.0}°"),
                        sel,
                        cx,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        move |_event, _window, cx| {
                            s_s.update(cx, |s, cx| {
                                s.tool_rotate_step = st;
                                cx.notify();
                            });
                        },
                    ),
                );
            }
            body = body
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child("Degrees per canvas click"))
                .child(steps)
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Drag the blue handle above a selected layer for free rotation about its pivot."),
                );
        }
        EditorTool::Move => {
            let mut cols = h_flex().gap_1().items_center().flex_wrap();
            for (hex_str, col_val) in palette {
                let s_c = state.clone();
                let sel = same_color(solid_color, col_val);
                cols =
                    cols.child(
                        swatch(format!("tool_solid_color_{hex_str}"), col_val, sel, cx)
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_c.update(cx, |s, cx| {
                                    s.tool_solid_color = col_val;
                                    cx.notify();
                                });
                            }),
                    );
            }
            body = body
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Default color for quick-add solids"),
                )
                .child(cols)
                .child(picker_button(
                    &solid_picker,
                    solid_color,
                    "tool_solid_color",
                    cx,
                ));
            if solid_picker.read(cx).expanded {
                body = body.child(crate::color_editor::render_color_editor(
                    &solid_picker,
                    "tool_solid_color",
                    solid_color,
                    panel,
                    cx,
                ));
            }
            body = body.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Drag layer bodies to move • corners/edges scale • top handle rotates • amber diamond moves the pivot."),
                );
        }
        EditorTool::Pen => {
            // Paint mode for newly drawn paths.
            let mut modes = h_flex().gap_1().items_center().flex_wrap();
            for (mode, id, label) in [
                (PathDrawMode::Both, "both", "Fill + Stroke"),
                (PathDrawMode::Fill, "fill", "Fill"),
                (PathDrawMode::Stroke, "stroke", "Stroke"),
            ] {
                let s_m = state.clone();
                let sel = path_mode == mode;
                modes =
                    modes.child(
                        chip(format!("tool_path_mode_{id}"), label.to_string(), sel, cx)
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_m.update(cx, |s, cx| {
                                    s.tool_path_mode = mode;
                                    cx.notify();
                                });
                            }),
                    );
            }
            // Stroke width presets.
            let mut widths = h_flex().gap_1().items_center().flex_wrap();
            for w in [1.0f32, 2.0, 4.0, 8.0, 16.0] {
                let s_w = state.clone();
                let sel = (path_width - w).abs() < 1e-4;
                widths = widths.child(
                    chip(
                        format!("tool_path_width_{w:.0}"),
                        format!("{w:.0}px"),
                        sel,
                        cx,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        move |_event, _window, cx| {
                            s_w.update(cx, |s, cx| {
                                s.tool_path_width = w;
                                cx.notify();
                            });
                        },
                    ),
                );
            }
            body = body
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("New paths draw with"),
                )
                .child(modes)
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Stroke width"),
                )
                .child(widths);
            // Trim lives on the selected path's own section (tool settings
            // hide on selection), so no trim button here.
            body = body.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Click the canvas to drop path points; switch tools to finish."),
            );
        }
        _ => {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(match tool {
                        EditorTool::Hand => "Drag the canvas to pan the view.",
                        _ => "Canvas tool active.",
                    }),
            );
        }
    }

    v_flex()
        .id("tool_settings_section")
        .test_support()
        .gap_2()
        .p_2()
        .rounded_sm()
        .bg(cx.theme().secondary)
        .child(
            h_flex()
                .gap_1p5()
                .items_center()
                .font_semibold()
                .text_xs()
                .text_color(cx.theme().foreground)
                .child(icon_box(tool_icon))
                .child(format!("Tool Settings ({tool_name})")),
        )
        .child(body)
        .into_any_element()
}

/// Collapsible inspector section card (Properties accordion) built on the
/// gpui-kit `Collapsible` primitive: header goes via `.child`, body via
/// `.content`, controlled with `.open`. Only the header always renders.
fn prop_section<F>(
    id: &'static str,
    title: String,
    _icon: IconName,
    expanded: bool,
    on_toggle: F,
    _cx: &App,
    body: Option<AnyElement>,
) -> AnyElement
where
    F: Fn(&mut App) + 'static,
{
    let header_el = h_flex()
        .id(SharedString::from(format!("props_section_{id}")))
        .test_support()
        .gap_1p5()
        .items_center()
        .font_semibold()
        .text_xs()
        .text_color(if expanded { ae::text() } else { ae::dim() })
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
            on_toggle(cx);
        })
        .child(
            div()
                .w(px(10.))
                .text_color(if expanded { ae::accent() } else { ae::dim() })
                .child(if expanded { "▾" } else { "▸" }),
        )
        .child(title)
        .into_any_element();
    let mut chrome = v_flex()
        .px_2()
        .py_1()
        .bg(ae::panel())
        .hover(|s| s.bg(ae::hover()))
        .child(header_el);
    if expanded {
        chrome = chrome.border_b_1().border_color(ae::border());
    }
    let chrome = chrome.into_any_element();
    let content = body
        .filter(|_| expanded)
        .map(|b| div().py_1p5().bg(ae::crypt()).child(b).into_any_element())
        .unwrap_or_else(|| div().into_any_element());
    div()
        .border_b_1()
        .border_color(ae::border())
        .child(
            Collapsible::new()
                .open(expanded)
                .child(chrome)
                .content(content),
        )
        .into_any_element()
}

/// Shared Fill row (three-mode None/Color/Gradient picker + stopwatch)
/// for the Rectangle / Ellipse / Path shape inspectors. Returns
/// `[fill_row, dialog?]` for `.children()`.
#[allow(clippy::too_many_arguments)]
fn shape_fill_row(
    fill: &project::Property<project::Color>,
    layer_id: &str,
    swatch_id: &'static str,
    state: &Entity<EditorState>,
    panel_entity: &Entity<PropertiesPanel>,
    panel: &PropertiesPanel,
    fill_editor: Entity<InspectorColorPicker>,
    grad_editor: &Entity<InspectorColorPicker>,
    cx: &App,
) -> Vec<AnyElement> {
    let fill_col = fill.value;
    let lid_fill = layer_id.to_string();
    let shape_hex = format!(
        "#{:02X}{:02X}{:02X}",
        (fill_col.r * 255.0).round() as u8,
        (fill_col.g * 255.0).round() as u8,
        (fill_col.b * 255.0).round() as u8
    );
    let shape_model_grad = state.read(cx).layer_fill_gradient(&lid_fill, "shape_fill");
    let shape_mode = panel
        .color_picker_mode
        .get("shape_fill")
        .map(|s| s.as_str())
        .unwrap_or(if shape_model_grad.is_some() {
            "gradient"
        } else if fill_col.a <= 0.0 {
            "none"
        } else {
            "color"
        });

    let is_shape_active = panel.active_color_picker.as_deref() == Some("shape_fill");
    let p_shape_picker = panel_entity.clone();
    let fill_editor_c = fill_editor.clone();

    let row = h_flex()
        .items_center()
        .justify_between()
        .text_xs()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(property_stopwatch(
                    state,
                    layer_id,
                    "shape.fill",
                    fill.is_animated(),
                    cx,
                ))
                .child(div().text_color(cx.theme().muted_foreground).child("Fill")),
        )
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(render_color_swatch(
                    swatch_id,
                    fill_col,
                    shape_mode,
                    shape_model_grad.clone(),
                    is_shape_active,
                    cx,
                    move |_event, window, cx| {
                        let opening = p_shape_picker.read(cx).active_color_picker.as_deref()
                            != Some("shape_fill");
                        p_shape_picker.update(cx, |this, cx| {
                            this.active_color_picker = if opening {
                                Some("shape_fill".to_string())
                            } else {
                                None
                            };
                            cx.notify();
                        });
                        if opening {
                            fill_editor_c.update(cx, |ed, cx| {
                                ed.snapshot_orig(fill_col);
                                cx.notify();
                            });
                            InspectorColorPicker::sync_inputs(&fill_editor_c, None, window, cx);
                        }
                    },
                ))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(shape_hex),
                ),
        )
        .into_any_element();
    let mut rows = vec![row];
    if is_shape_active {
        rows.push(
            render_three_mode_color_picker(
                "shape_fill",
                fill_col,
                panel,
                panel_entity,
                state,
                &fill_editor,
                grad_editor,
                cx,
            )
            .into_any_element(),
        );
    }
    rows
}

/// Shared Stroke color + Stroke Width rows for the Rectangle / Ellipse /
/// Path shape inspectors (one copy; commits go through the selected layer
/// so a single `shape_stroke` editor entity serves all three arms).
/// Returns `[stroke_row, editor_if_open, width_row]` for `.children()`.
fn shape_stroke_rows(
    stroke: &project::Property<project::Color>,
    stroke_width: &project::Property<f32>,
    stroke_editor: &Entity<InspectorColorPicker>,
    state: &Entity<EditorState>,
    layer_id: &str,
    panel_entity: &Entity<PropertiesPanel>,
    cx: &App,
) -> Vec<AnyElement> {
    let sc = stroke.value;
    let sw = stroke_width.value;
    let sc_hex = format!(
        "#{:02X}{:02X}{:02X}",
        (sc.r * 255.0).round() as u8,
        (sc.g * 255.0).round() as u8,
        (sc.b * 255.0).round() as u8
    );
    let open = stroke_editor.read(cx).expanded;
    let ed_toggle = stroke_editor.clone();
    let ed_render = stroke_editor.clone();
    let s_seed = state.clone();
    let stroke_row = h_flex()
        .items_center()
        .justify_between()
        .text_xs()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .gap_1p5()
                .items_center()
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child("Stroke"),
                )
                .child(
                    div()
                        .id("shape_stroke_swatch")
                        .test_support()
                        .w(px(20.))
                        .h(px(14.))
                        .rounded_sm()
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(Rgba {
                            r: sc.r,
                            g: sc.g,
                            b: sc.b,
                            a: sc.a,
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().foreground)
                        .child(sc_hex),
                )
                .child(
                    div()
                        .id("shape_stroke_wheel")
                        .test_support()
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .cursor_pointer()
                        .text_xs()
                        .text_color(if open {
                            cx.theme().accent_foreground
                        } else {
                            cx.theme().muted_foreground
                        })
                        .bg(if open {
                            cx.theme().accent
                        } else {
                            cx.theme().muted
                        })
                        .child(if open { "Close" } else { "Edit" })
                        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                            // Opening the editor seeds opaque into the model
                            // when the stroke is still transparent: picks
                            // build on the model color, so without this every
                            // pick would stay invisible (alpha 0 preserved).
                            // (The A slider can still take it back to 0.)
                            let seeded = stroke_editor_seed(sc);
                            if !open && seeded != sc {
                                s_seed.update(cx, |s, cx| {
                                    if let Some(lid) = s.selected_layer_id.clone() {
                                        let _ = s.set_layer_shape_stroke(&lid, seeded);
                                        cx.notify();
                                    }
                                });
                            }
                            ed_toggle.update(cx, |this, cx| {
                                this.set_expanded(!open, seeded);
                                cx.notify();
                            });
                            if !open {
                                InspectorColorPicker::sync_inputs(&ed_toggle, None, window, cx);
                            }
                        }),
                ),
        )
        .into_any_element();
    let width_row = h_flex()
        .items_center()
        .justify_between()
        .text_xs()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(property_stopwatch(
                    state,
                    layer_id,
                    "shape.stroke_width",
                    stroke_width.is_animated(),
                    cx,
                ))
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child("Stroke Width"),
                ),
        )
        .child(scrub_field(
            SharedString::from("shape_stroke_w_field"),
            "shape_stroke_width".to_string(),
            format!("{sw:.1}px"),
            None,
            None,
            state,
            panel_entity,
            cx,
            move |_| {},
            move |_| {},
        ))
        .into_any_element();
    let mut rows = vec![stroke_row];
    if open {
        rows.push(crate::color_editor::render_color_editor(
            &ed_render,
            "shape_stroke",
            sc,
            panel_entity,
            cx,
        ));
    }
    rows.push(width_row);
    rows
}

/// Cycle pill for a shape stroke enum (Stroke Ends / Stroke Joints):
/// shows the current value, click advances to the next option.
#[allow(clippy::too_many_arguments)]
fn shape_enum_pill(
    state: &Entity<EditorState>,
    layer_id: &str,
    id: SharedString,
    label: &str,
    current: &str,
    options: &[&str],
    set: fn(&mut EditorState, &str, &str) -> Result<(), String>,
    cx: &App,
) -> AnyElement {
    let s_set = state.clone();
    let lid = layer_id.to_string();
    let cur = current.to_lowercase();
    let opts: Vec<String> = options.iter().map(|s| s.to_string()).collect();
    let pos = opts.iter().position(|o| o == &cur).unwrap_or(0);
    let next = opts[(pos + 1) % opts.len()].clone();
    let shown = cur
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default()
        + cur.chars().skip(1).collect::<String>().as_str();
    h_flex()
        .items_center()
        .justify_between()
        .text_xs()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_color(cx.theme().muted_foreground)
                .child(label.to_string()),
        )
        .child(
            div()
                .id(id)
                .test_support()
                .cursor_pointer()
                .px_2()
                .py_0p5()
                .min_w(px(90.))
                .rounded_sm()
                .bg(cx.theme().muted)
                .hover(|s| {
                    s.bg(cx.theme().accent)
                        .text_color(cx.theme().accent_foreground)
                })
                .text_color(cx.theme().foreground)
                .text_center()
                .child(shown)
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    s_set.update(cx, |s, cx| {
                        let _ = set(s, &lid, &next);
                        cx.notify();
                    });
                }),
        )
        .into_any_element()
}

/// "Add Trim Path" button for shape STROKE sections without a trim effect.
fn add_trim_path_row(state: &Entity<EditorState>, cx: &App) -> AnyElement {
    let s_trim = state.clone();
    div()
        .id("shape_trim_path_add")
        .test_support()
        .cursor_pointer()
        .px_2()
        .py_0p5()
        .rounded_sm()
        .bg(cx.theme().muted)
        .hover(|s| {
            s.bg(cx.theme().accent)
                .text_color(cx.theme().accent_foreground)
        })
        .text_xs()
        .text_color(cx.theme().foreground)
        .child("Add Trim Path")
        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
            s_trim.update(cx, |s, cx| {
                let _ =
                    s.add_effect_to_selected_layer(project::EffectType::trim_path(0.0, 100.0, 0.0));
                cx.notify();
            });
        })
        .into_any_element()
}

/// STROKE parameter group for shape layers (Ends / Joints / Trim /
/// Dash): one collapsible card shared by Rectangle / Ellipse / Path.
/// Trim rows edit the layer's Trim Path effect in place (same widgets as
/// the Effects panel — no duplicated state); without the effect an
/// "Add Trim Path" button shows instead.
#[allow(clippy::too_many_arguments)]
fn shape_stroke_section<F>(
    state: &Entity<EditorState>,
    panel_entity: &Entity<PropertiesPanel>,
    layer: &project::Layer,
    line_cap: &str,
    line_join: &str,
    stroke_position: &str,
    dash: &project::Property<f32>,
    dash_gap: &project::Property<f32>,
    dash_offset: &project::Property<f32>,
    expanded: bool,
    on_toggle: F,
    cx: &App,
) -> AnyElement
where
    F: Fn(&mut App) + 'static,
{
    let lid = layer.id.clone();
    let mut body = v_flex()
        .gap_2()
        .child(shape_enum_pill(
            state,
            &lid,
            SharedString::from("shape_stroke_position"),
            "Stroke Position",
            stroke_position,
            &["inner", "center", "outer"],
            EditorState::set_layer_shape_stroke_position,
            cx,
        ))
        .child(shape_enum_pill(
            state,
            &lid,
            SharedString::from("shape_line_cap"),
            "Stroke Ends",
            line_cap,
            &["butt", "round", "square"],
            EditorState::set_layer_shape_line_cap,
            cx,
        ))
        .child(shape_enum_pill(
            state,
            &lid,
            SharedString::from("shape_line_join"),
            "Stroke Joints",
            line_join,
            &["miter", "round", "bevel"],
            EditorState::set_layer_shape_line_join,
            cx,
        ));
    // Trim Start/End/Offset (bound to the Trim Path effect when present).
    let trim = layer
        .effects
        .iter()
        .find(|e| matches!(e.effect_type, project::EffectType::TrimPath { .. }));
    match trim {
        Some(eff) => {
            for (field, label) in [
                ("start", "Trim Start"),
                ("end", "Trim End"),
                ("offset", "Trim Offset"),
            ] {
                let (val, anim) = eff
                    .get_param_property(field)
                    .map(|p| (p.value, p.is_animated()))
                    .unwrap_or((0.0, false));
                body = body.child(crate::widgets::widget_scalar(
                    crate::widgets::WidgetScalarArgs {
                        state: state,
                        panel: panel_entity,
                        layer_id: &lid,
                        eff_id: &eff.id,
                        field: field,
                        label: label,
                        display: format!("{val:.1}%"),
                        step: 1.0,
                        mult100: 100.0,
                        animated: anim,
                        commit: crate::widgets::ScalarCommit::Effect,
                        id_prefix: "stroke_",
                        cx: cx,
                    },
                ));
            }
        }
        None => {
            body = body.child(add_trim_path_row(state, cx));
        }
    }
    // Dash pattern (stopwatch + scrub/type, same pipeline as geometry).
    for (key, path, label, prop) in [
        ("shape_dash", "shape.dash", "Dash", dash),
        ("shape_dash_gap", "shape.dash_gap", "Dash Gap", dash_gap),
        (
            "shape_dash_offset",
            "shape.dash_offset",
            "Dash Offset",
            dash_offset,
        ),
    ] {
        body = body.child(
            h_flex()
                .items_center()
                .justify_between()
                .text_xs()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(property_stopwatch(
                            state,
                            &lid,
                            path,
                            prop.is_animated(),
                            cx,
                        ))
                        .child(div().text_color(cx.theme().muted_foreground).child(label)),
                )
                .child(scrub_field(
                    SharedString::from(format!("{key}_field")),
                    key.to_string(),
                    format!("{:.1}", prop.value),
                    None,
                    None,
                    state,
                    panel_entity,
                    cx,
                    move |_| {},
                    move |_| {},
                )),
        );
    }
    prop_section(
        "shape_stroke_section",
        "Stroke".to_string(),
        IconName::Pen,
        expanded,
        on_toggle,
        cx,
        Some(body.into_any_element()),
    )
}

/// Seed color for the shape stroke editor: a transparent current means
/// "no color chosen yet" (transparent stroke renders as an outline in the
/// fill color), so picking from the canvas must produce a visible stroke —
/// seed alpha to opaque. Dragging A back to 0 keeps the legacy look.
pub(crate) fn stroke_editor_seed(current: Color) -> Color {
    if current.a <= 0.0 {
        Color { a: 1.0, ..current }
    } else {
        current
    }
}

/// Width Profile (taper) group for shape layers: the reusable curve
/// editor over the layer's profile points, plus reset. Empty profile =
/// uniform stroke (the editor still renders so points can be added).
#[allow(clippy::too_many_arguments)]
fn shape_profile_section<F>(
    state: &Entity<EditorState>,
    panel_entity: &Entity<PropertiesPanel>,
    panel: &PropertiesPanel,
    layer: &project::Layer,
    profile: &[project::ProfilePoint],
    expanded: bool,
    on_toggle: F,
    cx: &App,
) -> AnyElement
where
    F: Fn(&mut App) + 'static,
{
    let lid = layer.id.clone();
    let key = format!("stroke_profile_{lid}");
    let sel = panel
        .curve_selected
        .get(&key)
        .copied()
        .unwrap_or(0)
        .min(profile.len().saturating_sub(1));
    let body = v_flex()
        .gap_2()
        .child(crate::widgets::curve_editor(
            crate::widgets::CurveEditorArgs {
                state: state,
                panel_entity: panel_entity,
                key: &key,
                target: CurveTarget::StrokeProfile {
                    layer_id: lid.clone(),
                },
                points: profile,
                selected: sel,
                spec: crate::widgets::CurveSpec::WIDTH_PROFILE,
                cx: cx,
            },
        ))
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(if profile.is_empty() {
                    "Uniform width — click the plot to add taper points"
                } else {
                    "Drag points to shape • right-click deletes"
                }),
        );
    prop_section(
        "shape_profile_section",
        "Width Profile".to_string(),
        IconName::SlidersHorizontal,
        expanded,
        on_toggle,
        cx,
        Some(body.into_any_element()),
    )
}

/// Nested twirl-down group inside an open card (applied-effect parameter
/// groups, AE Character / Paragraph groups, Shader Lab groups). The caret
/// pill is the only toggle hit-target so sibling controls (eye, trash,
/// presets) never collapse the group. Body mounts only while `open`.
fn nested_group<F>(
    toggle_id: SharedString,
    title: AnyElement,
    open: bool,
    on_toggle: F,
    content: AnyElement,
) -> AnyElement
where
    F: Fn(&mut App) + 'static,
{
    let header = h_flex()
        .gap_1p5()
        .items_center()
        .text_xs()
        .child(
            div()
                .id(toggle_id)
                .test_support()
                .cursor_pointer()
                .px_1()
                .text_color(ae::dim())
                .hover(|s| s.text_color(ae::text()))
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    on_toggle(cx);
                })
                .child(if open { "▾" } else { "▸" }),
        )
        .child(title);
    let body = if open {
        content
    } else {
        div().into_any_element()
    };
    Collapsible::new()
        .open(open)
        .child(header.into_any_element())
        .content(body)
        .into_any_element()
}

/// Compact scalar row for mask params: stopwatch, label, drag/wheel/type
/// scrub field. Param keys route through the `mask:` scrub prefix.
#[allow(clippy::too_many_arguments)]
fn mask_param_row(
    state: &Entity<EditorState>,
    panel_entity: &Entity<PropertiesPanel>,
    layer_id: &str,
    mask_id: &str,
    param_name: &'static str,
    label: &str,
    display: String,
    step: f32,
    cx: &App,
) -> AnyElement {
    let animated = state
        .read(cx)
        .active_composition()
        .and_then(|c| c.get_layer(layer_id))
        .and_then(|l| l.get_mask(mask_id))
        .and_then(|m| m.get_param_property(param_name))
        .map(|p| p.is_animated())
        .unwrap_or(false);
    let s_t = state.clone();
    let lid_t = layer_id.to_string();
    let mid_t = mask_id.to_string();
    let mult = (step * 100.0).round().max(1.0) as i64;
    h_flex()
        .items_center()
        .justify_between()
        .text_xs()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(
                    div()
                        .cursor_pointer()
                        .p_0p5()
                        .rounded_sm()
                        .hover(|s| s.bg(cx.theme().muted))
                        .text_color(if animated {
                            cx.theme().primary
                        } else {
                            cx.theme().muted_foreground
                        })
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_t.update(cx, |s, cx| {
                                let _ = s.toggle_mask_param_animation(&lid_t, &mid_t, param_name);
                                cx.notify();
                            });
                        })
                        .child(icon_box(IconName::Timer)),
                )
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(label.to_string()),
                ),
        )
        .child(scrub_field(
            SharedString::from(format!("param_mask_{param_name}_{mask_id}")),
            format!("mask:{layer_id}:{mask_id}:{param_name}:{mult}"),
            display,
            None,
            None,
            state,
            panel_entity,
            cx,
            move |_| {},
            move |_| {},
        ))
        .into_any_element()
}

/// Transform rows (Position / Rotation / Scale) for a mask's own
/// transform. Same scrub pipeline as [`mask_param_row`] — keys route
/// through the `mask:` scrub prefix (`position.x`, `position.y`,
/// `rotation`, `scale.x`, `scale.y`) — with a stopwatch per property.
fn mask_transform_rows(
    state: &Entity<EditorState>,
    panel_entity: &Entity<PropertiesPanel>,
    layer_id: &str,
    mask_id: &str,
    mask: &project::Mask,
    cx: &App,
) -> Vec<AnyElement> {
    // Stopwatch toggle for one transform component name.
    let stopwatch = |param: &'static str, animated: bool| {
        let s_t = state.clone();
        let lid_t = layer_id.to_string();
        let mid_t = mask_id.to_string();
        div()
            .cursor_pointer()
            .p_0p5()
            .rounded_sm()
            .hover(|s| s.bg(cx.theme().muted))
            .text_color(if animated {
                cx.theme().primary
            } else {
                cx.theme().muted_foreground
            })
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                s_t.update(cx, |s, cx| {
                    let _ = s.toggle_mask_param_animation(&lid_t, &mid_t, param);
                    cx.notify();
                });
            })
            .child(icon_box(IconName::Timer))
    };
    // Single-component scrub field.
    let field = |id: String, param: &'static str, display: String, mult: i64| {
        scrub_field(
            SharedString::from(id),
            format!("mask:{layer_id}:{mask_id}:{param}:{mult}"),
            display,
            None,
            None,
            state,
            panel_entity,
            cx,
            move |_| {},
            move |_| {},
        )
    };
    let pos = mask.transform.position.value;
    let rot = mask.transform.rotation.value;
    let scl = mask.transform.scale.value;
    let pos_row = h_flex()
        .items_center()
        .justify_between()
        .text_xs()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(stopwatch(
                    "position.x",
                    mask.transform_animated("position.x"),
                ))
                .child(icon_box(IconName::Move))
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child("Position"),
                ),
        )
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(field(
                    format!("param_mask_position_x_{mask_id}"),
                    "position.x",
                    format!("X: {:.1}", pos.x),
                    100,
                ))
                .child(field(
                    format!("param_mask_position_y_{mask_id}"),
                    "position.y",
                    format!("Y: {:.1}", pos.y),
                    100,
                )),
        )
        .into_any_element();
    let rot_row = h_flex()
        .items_center()
        .justify_between()
        .text_xs()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(stopwatch("rotation", mask.transform_animated("rotation")))
                .child(icon_box(IconName::RotateCw))
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child("Rotation"),
                ),
        )
        .child(field(
            format!("param_mask_rotation_{mask_id}"),
            "rotation",
            format!("{rot:.1}°"),
            100,
        ))
        .into_any_element();
    let scl_row = h_flex()
        .items_center()
        .justify_between()
        .text_xs()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(stopwatch("scale.x", mask.transform_animated("scale.x")))
                .child(icon_box(IconName::Maximize2))
                .child(div().text_color(cx.theme().muted_foreground).child("Scale")),
        )
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(field(
                    format!("param_mask_scale_x_{mask_id}"),
                    "scale.x",
                    format!("X: {:.1}%", scl.x),
                    100,
                ))
                .child(field(
                    format!("param_mask_scale_y_{mask_id}"),
                    "scale.y",
                    format!("Y: {:.1}%", scl.y),
                    100,
                )),
        )
        .into_any_element();
    vec![pos_row, rot_row, scl_row]
}

/// Compact scalar row for a keyframable text property: stopwatch (toggles
/// and navigates keyframes), label, and an AE-style scrub/click-type field.
#[allow(clippy::too_many_arguments, dead_code)]
fn text_param_row(
    state: &Entity<EditorState>,
    panel_entity: &Entity<PropertiesPanel>,
    layer_id: &str,
    prop_path: &'static str,
    scrub_key: &'static str,
    label: &str,
    display: String,
    step: f32,
    animated: bool,
    cx: &App,
) -> AnyElement {
    let mult = (step * 100.0).round().max(1.0) as i64;
    h_flex()
        .items_center()
        .justify_between()
        .text_xs()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(property_stopwatch(state, layer_id, prop_path, animated, cx))
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(label.to_string()),
                ),
        )
        .child(scrub_field(
            SharedString::from(format!("text_param_{scrub_key}")),
            format!("{scrub_key}:{mult}"),
            display,
            None,
            None,
            state,
            panel_entity,
            cx,
            move |_| {},
            move |_| {},
        ))
        .into_any_element()
}

/// Masks card body for the Properties panel: creation toolbar (AE parity:
/// numeric shapes, full-layer, shape/motion/text/trace sources), per-mask
/// enable, lock, rename, combine mode, invert, edit target, path keyframe
/// nav, scalar rows, shape dialog, delete.
#[allow(clippy::too_many_arguments)]
fn render_masks_section(
    state: &Entity<EditorState>,
    layer: &project::Layer,
    panel_entity: &Entity<PropertiesPanel>,
    combos: &HashMap<String, Entity<ComboboxState<SearchableVec<String>>>>,
    shape_view: Option<MaskShapeView>,
    rename_view: Option<MaskRenameView>,
    trace_open: bool,
    trace_opts: &project::AutoTraceOptions,
    trace_error: Option<String>,
    shape_clipboard: Option<String>,
    cx: &App,
) -> AnyElement {
    let lid = layer.id.clone();
    let mut col = v_flex().gap_2();
    if layer.masks.is_empty() {
        col = col.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("No masks. Add one, then edit its nodes in the viewport Path Editor."),
        );
    }
    let is_shape_layer = matches!(&layer.source, project::LayerSource::Shape { .. });
    let is_text_layer = matches!(&layer.source, project::LayerSource::Text { .. });

    // --- Creation toolbar (AE parity: Layer > Mask creation methods) ---
    {
        let s_mask = state.clone();
        let s_rect = state.clone();
        let s_ellipse = state.clone();
        let s_full = state.clone();
        let lid_mask = lid.clone();
        let lid_rect = lid.clone();
        let lid_ellipse = lid.clone();
        let lid_full = lid.clone();
        let p_rect = panel_entity.clone();
        let p_ellipse = panel_entity.clone();
        col = col.child(
            h_flex()
                .gap_1()
                .items_center()
                .text_xs()
                .child(
                    div()
                        .id("mask_add_button")
                        .test_support()
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(cx.theme().muted)
                        .hover(|s| {
                            s.bg(cx.theme().accent)
                                .text_color(cx.theme().accent_foreground)
                        })
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_mask.update(cx, |s, cx| {
                                if let Ok(mid) = s.add_mask_to_layer(&lid_mask) {
                                    s.set_active_mask_edit(Some((lid_mask.clone(), mid)));
                                }
                                cx.notify();
                            });
                        })
                        .child("+ Mask"),
                )
                .child(
                    div()
                        .id("mask_add_rect")
                        .test_support()
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(cx.theme().muted)
                        .hover(|s| {
                            s.bg(cx.theme().accent)
                                .text_color(cx.theme().accent_foreground)
                        })
                        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                            let mid = s_rect.update(cx, |s, cx| {
                                let mid = s
                                    .add_shaped_mask(&lid_rect, project::MaskShapeKind::Rectangle)
                                    .ok();
                                if let Some(ref m) = mid {
                                    s.set_active_mask_edit(Some((lid_rect.clone(), m.clone())));
                                }
                                cx.notify();
                                mid
                            });
                            if let Some(m) = mid {
                                p_rect.update(cx, |this, cx| {
                                    this.open_mask_shape_dialog(
                                        &lid_rect,
                                        &m,
                                        project::MaskShapeKind::Rectangle,
                                        window,
                                        cx,
                                    );
                                });
                            }
                        })
                        .child("+ Rect"),
                )
                .child(
                    div()
                        .id("mask_add_ellipse")
                        .test_support()
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(cx.theme().muted)
                        .hover(|s| {
                            s.bg(cx.theme().accent)
                                .text_color(cx.theme().accent_foreground)
                        })
                        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                            let mid = s_ellipse.update(cx, |s, cx| {
                                let mid = s
                                    .add_shaped_mask(&lid_ellipse, project::MaskShapeKind::Ellipse)
                                    .ok();
                                if let Some(ref m) = mid {
                                    s.set_active_mask_edit(Some((lid_ellipse.clone(), m.clone())));
                                }
                                cx.notify();
                                mid
                            });
                            if let Some(m) = mid {
                                p_ellipse.update(cx, |this, cx| {
                                    this.open_mask_shape_dialog(
                                        &lid_ellipse,
                                        &m,
                                        project::MaskShapeKind::Ellipse,
                                        window,
                                        cx,
                                    );
                                });
                            }
                        })
                        .child("+ Ellipse"),
                )
                .child(
                    div()
                        .id("mask_add_full")
                        .test_support()
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(cx.theme().muted)
                        .hover(|s| {
                            s.bg(cx.theme().accent)
                                .text_color(cx.theme().accent_foreground)
                        })
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_full.update(cx, |s, cx| {
                                if let Ok(mid) = s.add_layer_sized_mask(&lid_full) {
                                    s.set_active_mask_edit(Some((lid_full.clone(), mid)));
                                }
                                cx.notify();
                            });
                        })
                        .child("+ Full"),
                ),
        );
    }
    // --- Source toolbar: shape / motion / text / trace (AE parity) ---
    {
        let s_paste = state.clone();
        let s_motion = state.clone();
        let s_text = state.clone();
        let lid_paste = lid.clone();
        let lid_motion = lid.clone();
        let lid_text = lid.clone();
        let lid_copy = lid.clone();
        let p_trace = panel_entity.clone();
        let p_copy = panel_entity.clone();
        let clipboard_src = shape_clipboard.clone();
        let mut row = h_flex().gap_1().items_center().text_xs();
        // Cross-layer shape copy: arm on a shape layer, paste anywhere.
        if is_shape_layer {
            let armed = clipboard_src.as_deref() == Some(lid_copy.as_str());
            row = row.child(
                div()
                    .id("mask_copy_shape")
                    .test_support()
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(if armed {
                        cx.theme().primary
                    } else {
                        cx.theme().muted
                    })
                    .text_color(if armed {
                        cx.theme().primary_foreground
                    } else {
                        cx.theme().foreground
                    })
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        p_copy.update(cx, |this, cx| {
                            this.shape_clipboard =
                                if armed { None } else { Some(lid_copy.clone()) };
                            cx.notify();
                        });
                    })
                    .child(if armed {
                        "Shape Armed (Clear)"
                    } else {
                        "Copy Shape"
                    }),
            );
        }
        if let Some(src) = clipboard_src {
            if src != lid {
                row = row.child(
                    div()
                        .id("mask_paste_shape")
                        .test_support()
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(cx.theme().muted)
                        .hover(|s| {
                            s.bg(cx.theme().accent)
                                .text_color(cx.theme().accent_foreground)
                        })
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_paste.update(cx, |s, cx| {
                                if let Ok(mid) = s.shape_path_to_mask(&src, &lid_paste) {
                                    s.set_active_mask_edit(Some((lid_paste.clone(), mid)));
                                }
                                cx.notify();
                            });
                        })
                        .child("Paste Shape→Mask"),
                );
            }
        }
        row = row
            .child(
                div()
                    .id("mask_from_motion")
                    .test_support()
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(cx.theme().muted)
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        s_motion.update(cx, |s, cx| {
                            if let Ok(mid) = s.motion_path_to_mask(&lid_motion, &lid_motion) {
                                s.set_active_mask_edit(Some((lid_motion.clone(), mid)));
                            }
                            cx.notify();
                        });
                    })
                    .child("Motion→Mask"),
            )
            .child(
                div()
                    .id("mask_trace_toggle")
                    .test_support()
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(if trace_open {
                        cx.theme().primary
                    } else {
                        cx.theme().muted
                    })
                    .text_color(if trace_open {
                        cx.theme().primary_foreground
                    } else {
                        cx.theme().foreground
                    })
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        p_trace.update(cx, |this, cx| {
                            this.trace_open = !this.trace_open;
                            cx.notify();
                        });
                    })
                    .child("Trace…"),
            );
        if is_text_layer {
            row = row.child(
                div()
                    .id("mask_from_text")
                    .test_support()
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(cx.theme().muted)
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        s_text.update(cx, |s, cx| {
                            let _ = s.create_masks_from_text(&lid_text);
                            cx.notify();
                        });
                    })
                    .child("Text→Masks"),
            );
        }
        col = col.child(row);
    }
    // --- Auto-trace block (AE Layer > Auto-trace dialog parity) ---
    if trace_open {
        let p_chan = panel_entity.clone();
        let p_thr_m = panel_entity.clone();
        let p_thr_p = panel_entity.clone();
        let p_tol_m = panel_entity.clone();
        let p_tol_p = panel_entity.clone();
        let p_area_m = panel_entity.clone();
        let p_area_p = panel_entity.clone();
        let p_rnd_m = panel_entity.clone();
        let p_rnd_p = panel_entity.clone();
        let p_inv = panel_entity.clone();
        let p_new = panel_entity.clone();
        let p_range = panel_entity.clone();
        let p_run = panel_entity.clone();
        let s_run = state.clone();
        let lid_run = lid.clone();
        let opts_run = trace_opts.clone();
        // Small -/value/+ stepper (mutates panel.trace_opts directly).
        #[allow(clippy::too_many_arguments)]
        fn trace_stepper(
            _id_prefix: &str,
            label: &str,
            value: String,
            minus: Entity<PropertiesPanel>,
            plus: Entity<PropertiesPanel>,
            apply: fn(&mut project::AutoTraceOptions, f32),
            step: f32,
            cx: &App,
        ) -> AnyElement {
            let m = minus.clone();
            let p = plus.clone();
            h_flex()
                .gap_1()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .w(px(78.))
                        .text_color(cx.theme().muted_foreground)
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .cursor_pointer()
                        .px_1p5()
                        .rounded_sm()
                        .bg(cx.theme().muted)
                        .hover(|s| s.bg(cx.theme().accent))
                        .text_xs()
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            m.update(cx, |this, cx| {
                                apply(&mut this.trace_opts, -step);
                                cx.notify();
                            });
                        })
                        .child("−"),
                )
                .child(
                    div()
                        .text_xs()
                        .min_w(px(52.))
                        .items_center()
                        .justify_center()
                        .flex()
                        .child(value),
                )
                .child(
                    div()
                        .cursor_pointer()
                        .px_1p5()
                        .rounded_sm()
                        .bg(cx.theme().muted)
                        .hover(|s| s.bg(cx.theme().accent))
                        .text_xs()
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            p.update(cx, |this, cx| {
                                apply(&mut this.trace_opts, step);
                                cx.notify();
                            });
                        })
                        .child("+"),
                )
                .into_any_element()
        }
        let mut tcol = v_flex()
            .id("mask_trace_block")
            .test_support()
            .p_2()
            .gap_1()
            .rounded_sm()
            .bg(cx.theme().secondary);
        tcol = tcol.child(
            h_flex()
                .gap_1()
                .items_center()
                .text_xs()
                .child(
                    div()
                        .text_xs()
                        .w(px(78.))
                        .text_color(cx.theme().muted_foreground)
                        .child("Channel"),
                )
                .child(
                    div()
                        .id("mask_trace_channel")
                        .test_support()
                        .cursor_pointer()
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(cx.theme().muted)
                        .hover(|s| {
                            s.bg(cx.theme().accent)
                                .text_color(cx.theme().accent_foreground)
                        })
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            p_chan.update(cx, |this, cx| {
                                this.trace_opts.channel = this.trace_opts.channel.cycle();
                                cx.notify();
                            });
                        })
                        .child(trace_opts.channel.label().to_string()),
                )
                .child(
                    div()
                        .cursor_pointer()
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(cx.theme().muted)
                        .hover(|s| {
                            s.bg(cx.theme().accent)
                                .text_color(cx.theme().accent_foreground)
                        })
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            p_range.update(cx, |this, cx| {
                                this.trace_opts.range = match this.trace_opts.range {
                                    project::TraceRange::CurrentFrame => {
                                        project::TraceRange::WorkArea
                                    }
                                    project::TraceRange::WorkArea => {
                                        project::TraceRange::CurrentFrame
                                    }
                                };
                                cx.notify();
                            });
                        })
                        .child(trace_opts.range.label().to_string()),
                ),
        );
        tcol = tcol
            .child(trace_stepper(
                "thr",
                "Threshold",
                format!("{:.0}%", trace_opts.threshold_pct),
                p_thr_m,
                p_thr_p,
                |o, d| o.threshold_pct = (o.threshold_pct + d).clamp(0.0, 100.0),
                5.0,
                cx,
            ))
            .child(trace_stepper(
                "tol",
                "Tolerance",
                format!("{:.1} px", trace_opts.tolerance_px),
                p_tol_m,
                p_tol_p,
                |o, d| o.tolerance_px = (o.tolerance_px + d).max(0.0),
                0.5,
                cx,
            ))
            .child(trace_stepper(
                "area",
                "Min Area",
                format!("{:.0} px", trace_opts.min_area_px),
                p_area_m,
                p_area_p,
                |o, d| o.min_area_px = (o.min_area_px + d).max(0.0),
                4.0,
                cx,
            ))
            .child(trace_stepper(
                "rnd",
                "Roundness",
                format!("{:.0}%", trace_opts.corner_roundness),
                p_rnd_m,
                p_rnd_p,
                |o, d| o.corner_roundness = (o.corner_roundness + d).clamp(0.0, 100.0),
                10.0,
                cx,
            ));
        tcol = tcol.child(
            h_flex()
                .gap_1()
                .items_center()
                .text_xs()
                .child(
                    div()
                        .cursor_pointer()
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(if trace_opts.invert {
                            cx.theme().primary
                        } else {
                            cx.theme().muted
                        })
                        .text_color(if trace_opts.invert {
                            cx.theme().primary_foreground
                        } else {
                            cx.theme().foreground
                        })
                        .hover(|s| s.bg(cx.theme().accent))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            p_inv.update(cx, |this, cx| {
                                this.trace_opts.invert = !this.trace_opts.invert;
                                cx.notify();
                            });
                        })
                        .child(if trace_opts.invert {
                            "Inverted"
                        } else {
                            "Invert"
                        }),
                )
                .child(
                    div()
                        .cursor_pointer()
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(if trace_opts.apply_to_new_layer {
                            cx.theme().primary
                        } else {
                            cx.theme().muted
                        })
                        .text_color(if trace_opts.apply_to_new_layer {
                            cx.theme().primary_foreground
                        } else {
                            cx.theme().foreground
                        })
                        .hover(|s| s.bg(cx.theme().accent))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            p_new.update(cx, |this, cx| {
                                this.trace_opts.apply_to_new_layer =
                                    !this.trace_opts.apply_to_new_layer;
                                cx.notify();
                            });
                        })
                        .child(if trace_opts.apply_to_new_layer {
                            "New Layer: On"
                        } else {
                            "New Layer: Off"
                        }),
                )
                .child(
                    div()
                        .id("mask_trace_run")
                        .test_support()
                        .cursor_pointer()
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(cx.theme().primary)
                        .text_color(cx.theme().primary_foreground)
                        .hover(|s| {
                            s.bg(cx.theme().accent)
                                .text_color(cx.theme().accent_foreground)
                        })
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            let res = s_run.update(cx, |s, cx| {
                                let r = s.auto_trace_masks(&lid_run, &opts_run);
                                cx.notify();
                                r
                            });
                            match res {
                                Ok(ids) => {
                                    if let Some(first) = ids.first() {
                                        let lid_a = lid_run.clone();
                                        let mid_a = first.clone();
                                        s_run.update(cx, |s, cx| {
                                            s.set_active_mask_edit(Some((lid_a, mid_a)));
                                            cx.notify();
                                        });
                                    }
                                    p_run.update(cx, |this, cx| {
                                        this.trace_error = None;
                                        cx.notify();
                                    });
                                }
                                Err(e) => {
                                    p_run.update(cx, |this, cx| {
                                        this.trace_error = Some(e);
                                        cx.notify();
                                    });
                                }
                            }
                        })
                        .child("Run Trace"),
                ),
        );
        if let Some(err) = trace_error {
            tcol = tcol.child(div().text_xs().text_color(ae::danger()).child(err));
        }
        col = col.child(tcol);
    }
    for mask in &layer.masks {
        let mid = mask.id.clone();
        let is_editing = state.read(cx).active_mask_edit == Some((lid.clone(), mid.clone()));
        let s_toggle = state.clone();
        let s_inv = state.clone();
        let s_del = state.clone();
        let s_edit = state.clone();
        let s_add = state.clone();
        let s_k = state.clone();
        let s_p = state.clone();
        let s_n = state.clone();
        let s_lock = state.clone();
        let lid_t = lid.clone();
        let mid_t = mid.clone();
        let lid_i = lid.clone();
        let mid_i = mid.clone();
        let lid_d = lid.clone();
        let mid_d = mid.clone();
        let lid_e = lid.clone();
        let mid_e = mid.clone();
        let lid_k = lid.clone();
        let mid_k = mid.clone();
        let lid_p = lid.clone();
        let mid_p = mid.clone();
        let lid_n = lid.clone();
        let mid_n = mid.clone();
        let lid_c = lid.clone();
        let mid_c = mid.clone();
        let lid_l = lid.clone();
        let mid_l = mid.clone();
        let locked_now = mask.locked;
        let lid_r = lid.clone();
        let mid_r = mid.clone();
        let p_r = panel_entity.clone();
        let mask_name_now = mask.name.clone();
        let renaming_here =
            rename_view.as_ref().map(|v| v.target.clone()) == Some((lid.clone(), mid.clone()));

        let current_tc = state.read(cx).current_timecode();
        let path_kf = mask.path.has_keyframe_at(&current_tc);
        let path_prev = mask.path.previous_keyframe_time(&current_tc).is_some();
        let path_next = mask.path.next_keyframe_time(&current_tc).is_some();
        let node_count = mask.path.value.points.len();
        let is_closed = mask.path.value.closed;

        let mut box_el = v_flex()
            .id(SharedString::from(format!("mask_box_{mid}")))
            .test_support()
            .p_2()
            .rounded_sm()
            .bg(cx.theme().secondary)
            .gap_1p5();

        // Header Row 1: Eye, Name, Rename, and on right side: Lock, Delete.
        box_el = box_el.child(
            h_flex()
                .items_center()
                .justify_between()
                .text_xs()
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .id(SharedString::from(format!("mask_toggle_{mid}")))
                                .test_support()
                                .cursor_pointer()
                                .w(px(14.))
                                .h(px(14.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(if mask.enabled {
                                    cx.theme().foreground
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_toggle.update(cx, |s, cx| {
                                        let _ = s.toggle_mask_enabled(&lid_t, &mid_t);
                                        cx.notify();
                                    });
                                })
                                .child(if mask.enabled {
                                    icon_box(IconName::Eye)
                                } else {
                                    icon_box(IconName::EyeOff)
                                }),
                        )
                        .child(match rename_view.clone() {
                            Some(v) if v.target == (lid.clone(), mid.clone()) => {
                                Input::new(&v.editor).w(px(110.)).into_any_element()
                            }
                            _ => div()
                                .font_semibold()
                                .min_w_0()
                                .overflow_hidden()
                                .text_color(if mask.enabled {
                                    cx.theme().foreground
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .child(format!(
                                    "{} · {} pts{}{}",
                                    mask.name,
                                    node_count,
                                    if is_closed { " · closed" } else { "" },
                                    if mask.locked { " · locked" } else { "" }
                                ))
                                .into_any_element(),
                        })
                        .child(
                            div()
                                .id(SharedString::from(format!("mask_rename_{mid}")))
                                .test_support()
                                .cursor_pointer()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .bg(cx.theme().muted)
                                .hover(|s| {
                                    s.bg(cx.theme().accent)
                                        .text_color(cx.theme().accent_foreground)
                                })
                                .text_xs()
                                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                    p_r.update(cx, |this, cx| {
                                        this.begin_mask_rename(
                                            &lid_r,
                                            &mid_r,
                                            mask_name_now.clone(),
                                            window,
                                            cx,
                                        );
                                    });
                                })
                                .child(if renaming_here {
                                    "Renaming…"
                                } else {
                                    "Rename"
                                }),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(
                            div()
                                .id(SharedString::from(format!("mask_lock_{mid}")))
                                .test_support()
                                .cursor_pointer()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .bg(if mask.locked {
                                    cx.theme().primary
                                } else {
                                    cx.theme().muted
                                })
                                .text_color(if mask.locked {
                                    cx.theme().primary_foreground
                                } else {
                                    cx.theme().foreground
                                })
                                .hover(|s| {
                                    s.bg(cx.theme().accent)
                                        .text_color(cx.theme().accent_foreground)
                                })
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_lock.update(cx, |s, cx| {
                                        let _ = s.set_mask_locked(&lid_l, &mid_l, !locked_now);
                                        cx.notify();
                                    });
                                })
                                .child(if mask.locked { "Locked" } else { "Lock" }),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("mask_delete_{mid}")))
                                .test_support()
                                .cursor_pointer()
                                .w(px(16.))
                                .h(px(16.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(cx.theme().muted_foreground)
                                .hover(|s| s.text_color(ae::danger()))
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_del.update(cx, |s, cx| {
                                        let _ = s.remove_layer_mask(&lid_d, &mid_d);
                                        cx.notify();
                                    });
                                })
                                .child(icon_box(IconName::Trash)),
                        ),
                ),
        );

        // Second row: Mode dropdown, invert, path open/close, edit target, path keys.
        box_el = box_el.child(
            h_flex()
                .gap_1()
                .flex_wrap()
                .items_center()
                .text_xs()
                .child(
                    div()
                        .id(SharedString::from(format!("mask_mode_{mid}")))
                        .test_support()
                        .w(px(108.))
                        .child({
                            let key = format!("mask_mode_{mid}");
                            if let Some(cb) = combos.get(&key) {
                                Combobox::new(cb)
                                    .menu_width(px(260.))
                                    .small()
                                    .into_any_element()
                            } else {
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(mask.mode.label())
                                    .into_any_element()
                            }
                        }),
                )
                .child(
                    div()
                        .cursor_pointer()
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .bg(if mask.invert {
                            cx.theme().primary
                        } else {
                            cx.theme().muted
                        })
                        .text_color(if mask.invert {
                            cx.theme().primary_foreground
                        } else {
                            cx.theme().foreground
                        })
                        .hover(|s| s.bg(cx.theme().accent))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_inv.update(cx, |s, cx| {
                                let _ = s.toggle_mask_invert(&lid_i, &mid_i);
                                cx.notify();
                            });
                        })
                        .child(if mask.invert { "Inverted" } else { "Invert" }),
                )
                .child(
                    div()
                        .cursor_pointer()
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .bg(cx.theme().muted)
                        .hover(|s| s.bg(cx.theme().accent))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_add.update(cx, |s, cx| {
                                let cur = s
                                    .active_composition()
                                    .and_then(|c| c.get_layer(&lid_c))
                                    .and_then(|l| l.get_mask(&mid_c))
                                    .map(|m| m.path.value.closed)
                                    .unwrap_or(false);
                                let _ = s.set_mask_closed(&lid_c, &mid_c, !cur);
                                cx.notify();
                            });
                        })
                        .child(if is_closed { "Open Path" } else { "Close Path" }),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("mask_edit_{mid}")))
                        .test_support()
                        .cursor_pointer()
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .bg(if is_editing {
                            cx.theme().primary
                        } else {
                            cx.theme().muted
                        })
                        .text_color(if is_editing {
                            cx.theme().primary_foreground
                        } else {
                            cx.theme().foreground
                        })
                        .hover(|s| s.bg(cx.theme().accent))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_edit.update(cx, |s, cx| {
                                // Entering edit mode also selects the
                                // layer so the overlay is visible.
                                s.select_layer(Some(lid_e.clone()));
                                if s.active_mask_edit == Some((lid_e.clone(), mid_e.clone())) {
                                    s.set_active_mask_edit(None);
                                } else {
                                    s.set_active_mask_edit(Some((lid_e.clone(), mid_e.clone())));
                                }
                                cx.notify();
                            });
                        })
                        .child(if is_editing {
                            "Editing…"
                        } else {
                            "Edit Nodes"
                        }),
                )
                .child({
                    let s_shape = state.clone();
                    let p_shape = panel_entity.clone();
                    let lid_s = lid.clone();
                    let mid_s = mid.clone();
                    let dialog_open = shape_view.as_ref().map(|v| v.target.clone())
                        == Some((lid.clone(), mid.clone()));
                    div()
                        .id(SharedString::from(format!("mask_shape_{mid}")))
                        .test_support()
                        .cursor_pointer()
                        .px_1p5()
                        .py_0p5()
                        .rounded_sm()
                        .bg(if dialog_open {
                            cx.theme().primary
                        } else {
                            cx.theme().muted
                        })
                        .text_color(if dialog_open {
                            cx.theme().primary_foreground
                        } else {
                            cx.theme().foreground
                        })
                        .hover(|s| s.bg(cx.theme().accent))
                        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                            if dialog_open {
                                p_shape.update(cx, |this, cx| {
                                    this.mask_shape_editors = None;
                                    cx.notify();
                                });
                            } else {
                                // Guess the primitive from the current path.
                                let kind = s_shape.update(cx, |s, _| {
                                    s.active_composition()
                                        .and_then(|c| c.get_layer(&lid_s))
                                        .and_then(|l| l.get_mask(&mid_s))
                                        .map(|m| {
                                            let pts = &m.path.value.points;
                                            if pts.len() == 4
                                                && pts.iter().all(|p| {
                                                    p.kind == project::PathPointKind::Smooth
                                                })
                                            {
                                                project::MaskShapeKind::Ellipse
                                            } else {
                                                project::MaskShapeKind::Rectangle
                                            }
                                        })
                                        .unwrap_or(project::MaskShapeKind::Rectangle)
                                });
                                p_shape.update(cx, |this, cx| {
                                    this.open_mask_shape_dialog(&lid_s, &mid_s, kind, window, cx);
                                });
                            }
                        })
                        .child("Shape…")
                })
                .child(
                    h_flex()
                        .gap_0p5()
                        .items_center()
                        .child(
                            div()
                                .cursor_pointer()
                                .px_0p5()
                                .text_color(if path_prev {
                                    cx.theme().foreground
                                } else {
                                    cx.theme().muted_foreground.opacity(0.3)
                                })
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    if path_prev {
                                        s_k.update(cx, |s, cx| {
                                            let _ = s.seek_mask_path_keyframe(&lid_k, &mid_k, -1);
                                            cx.notify();
                                        });
                                    }
                                })
                                .child("◂"),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("mask_pathkf_{mid}")))
                                .test_support()
                                .cursor_pointer()
                                .px_0p5()
                                .text_color(if path_kf {
                                    ae::amber().into()
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .hover(|s| s.text_color(ae::white()))
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_p.update(cx, |s, cx| {
                                        let _ = s.toggle_mask_path_keyframe_at_current_time(
                                            &lid_p, &mid_p,
                                        );
                                        cx.notify();
                                    });
                                })
                                .child("◆"),
                        )
                        .child(
                            div()
                                .cursor_pointer()
                                .px_0p5()
                                .text_color(if path_next {
                                    cx.theme().foreground
                                } else {
                                    cx.theme().muted_foreground.opacity(0.3)
                                })
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    if path_next {
                                        s_n.update(cx, |s, cx| {
                                            let _ = s.seek_mask_path_keyframe(&lid_n, &mid_n, 1);
                                            cx.notify();
                                        });
                                    }
                                })
                                .child("▸"),
                        ),
                ),
        );

        // Scalar rows: opacity / feather / expansion, then the mask's own
        // transform (Position / Rotation / Scale).
        box_el = box_el
            .child(mask_param_row(
                state,
                panel_entity,
                &lid,
                &mid,
                "opacity",
                "Opacity",
                format!("{:.0}%", mask.opacity.value),
                1.0,
                cx,
            ))
            .child(mask_param_row(
                state,
                panel_entity,
                &lid,
                &mid,
                "feather",
                "Feather",
                format!("{:.1} px", mask.feather.value),
                0.5,
                cx,
            ))
            .child(mask_param_row(
                state,
                panel_entity,
                &lid,
                &mid,
                "expansion",
                "Expansion",
                format!("{:+.1} px", mask.expansion.value),
                0.5,
                cx,
            ))
            .children(mask_transform_rows(
                state,
                panel_entity,
                &lid,
                &mid,
                mask,
                cx,
            ));

        // Mask Shape dialog (numeric bounding box, AE parity).
        if let Some(view) = shape_view.clone() {
            if view.target == (lid.clone(), mid.clone()) {
                let p_apply = panel_entity.clone();
                let p_kind = panel_entity.clone();
                let p_close = panel_entity.clone();
                let lid_a = lid.clone();
                let mid_a = mid.clone();
                let field = |label: &str, ed: &Entity<InputState>| {
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .w(px(14.))
                                .text_color(cx.theme().muted_foreground)
                                .child(label.to_string()),
                        )
                        .child(Input::new(ed).w(px(64.)))
                };
                box_el = box_el.child(
                    v_flex()
                        .id(SharedString::from(format!("mask_shape_dialog_{mid}")))
                        .test_support()
                        .p_2()
                        .gap_1()
                        .rounded_sm()
                        .bg(cx.theme().muted)
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .text_xs()
                                .child(
                                    div()
                                        .cursor_pointer()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(cx.theme().secondary)
                                        .hover(|s| {
                                            s.bg(cx.theme().accent)
                                                .text_color(cx.theme().accent_foreground)
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            move |_event, _window, cx| {
                                                p_kind.update(cx, |this, cx| {
                                                    if let Some(ed) =
                                                        this.mask_shape_editors.as_mut()
                                                    {
                                                        ed.kind = ed.kind.cycle();
                                                    }
                                                    cx.notify();
                                                });
                                            },
                                        )
                                        .child(view.kind.label().to_string()),
                                )
                                .child(field("X", &view.x))
                                .child(field("Y", &view.y)),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .text_xs()
                                .child(field("W", &view.w))
                                .child(field("H", &view.h)),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .text_xs()
                                .child(
                                    div()
                                        .cursor_pointer()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(cx.theme().primary)
                                        .text_color(cx.theme().primary_foreground)
                                        .hover(|s| {
                                            s.bg(cx.theme().accent)
                                                .text_color(cx.theme().accent_foreground)
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            move |_event, _window, cx| {
                                                p_apply.update(cx, |this, cx| {
                                                    if let Some(ed) =
                                                        this.mask_shape_editors.as_ref()
                                                    {
                                                        let kind = ed.kind;
                                                        let parse = |t: &str, fb: f32| {
                                                            t.trim().parse::<f32>().unwrap_or(fb)
                                                        };
                                                        // Fall back to the live bounds per field.
                                                        let (bx, by, bw, bh) = this
                                                            .state
                                                            .read(cx)
                                                            .active_composition()
                                                            .and_then(|c| c.get_layer(&lid_a))
                                                            .and_then(|l| l.get_mask(&mid_a))
                                                            .and_then(|m| m.path.value.bounds())
                                                            .map(|(mn, mx)| {
                                                                (
                                                                    mn.x,
                                                                    mn.y,
                                                                    mx.x - mn.x,
                                                                    mx.y - mn.y,
                                                                )
                                                            })
                                                            .unwrap_or((0.0, 0.0, 200.0, 200.0));
                                                        let (x, y, w, h) = (
                                                            parse(&ed.x_text, bx),
                                                            parse(&ed.y_text, by),
                                                            parse(&ed.w_text, bw),
                                                            parse(&ed.h_text, bh),
                                                        );
                                                        this.state.update(cx, |s, cx| {
                                                            let _ = s.set_mask_shape_numeric(
                                                                crate::state::masks::MaskShapeNumericArgs {
                                                                    layer_id: &lid_a,
                                                                    mask_id: &mid_a,
                                                                    kind: kind,
                                                                    x: x,
                                                                    y: y,
                                                                    w: w,
                                                                    h: h,
                                                                },
                                                            );
                                                            cx.notify();
                                                        });
                                                        this.mask_shape_editors = None;
                                                    }
                                                    cx.notify();
                                                });
                                            },
                                        )
                                        .child("Apply"),
                                )
                                .child(
                                    div()
                                        .cursor_pointer()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(cx.theme().secondary)
                                        .hover(|s| {
                                            s.bg(cx.theme().accent)
                                                .text_color(cx.theme().accent_foreground)
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            move |_event, _window, cx| {
                                                p_close.update(cx, |this, cx| {
                                                    this.mask_shape_editors = None;
                                                    cx.notify();
                                                });
                                            },
                                        )
                                        .child("Close"),
                                ),
                        ),
                );
            }
        }

        col = col.child(box_el);
    }

    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_applied_effects(
    state: &Entity<EditorState>,
    layer: &project::Layer,
    panel_entity: &Entity<PropertiesPanel>,
    chroma_color_picker: &Entity<InspectorColorPicker>,
    tint_black_color_picker: &Entity<InspectorColorPicker>,
    tint_white_color_picker: &Entity<InspectorColorPicker>,
    shadow_color_picker: &Entity<InspectorColorPicker>,
    shader_editor_open: Option<String>,
    shader_editor: Option<Entity<TextareaState>>,
    wheels: &HashMap<(String, String), Entity<InspectorColorPicker>>,
    ui: &PropUi,
    selects: &HashMap<(String, String), Entity<ComboboxState<SearchableVec<String>>>>,
    enums: &HashMap<(String, String), Entity<ComboboxState<SearchableVec<String>>>>,
    balance_cats: &HashMap<String, Entity<ComboboxState<SearchableVec<String>>>>,
    collapsed: &HashSet<String>,
    group_collapsed: &HashSet<String>,
    fx_drag: &Option<(String, usize)>,
    fx_hover: &Option<usize>,
    cx: &App,
) -> AnyElement {
    if layer.effects.is_empty() {
        div()
            .id("no_effects_applied")
            .test_support()
            .p_2()
            .rounded_sm()
            .bg(cx.theme().secondary)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child("No effects applied. Click an effect in the Effects tab to apply.")
            .into_any_element()
    } else {
        let mut fx_col = v_flex().id("applied_effects_list").test_support().gap_2();
        for (fx_idx, effect) in layer.effects.iter().enumerate() {
            let eff_id = effect.id.clone();
            let eff_id_toggle = effect.id.clone();
            let eff_id_del = effect.id.clone();
            let eff_id_disc = effect.id.clone();
            let eff_id_drag = effect.id.clone();
            let s_toggle = state.clone();
            let s_del = state.clone();
            let p_disc = panel_entity.clone();
            let p_drag = panel_entity.clone();
            let p_hover = panel_entity.clone();
            let row_idx = fx_idx;
            // Nested-collapsible state: expanded by default; explicit
            // user collapses stick in `collapsed`.
            let fx_open = !collapsed.contains(&eff_id);

            // Parameter body (nested inside the collapsible card below).
            let mut effect_box = v_flex().gap_1p5();

            let has_any_modifier = layer
                .modifier_graphs
                .keys()
                .any(|k| k.starts_with(&format!("effect:{}:", effect.id)));

            let header_row = h_flex()
                .items_center()
                .justify_between()
                .text_xs()
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "effect_disclosure_{}",
                                    effect.id
                                )))
                                .test_support()
                                .cursor_pointer()
                                .w(px(10.))
                                .text_color(cx.theme().muted_foreground)
                                .hover(|s| s.text_color(ae::text()))
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    let key = eff_id_disc.clone();
                                    p_disc.update(cx, |this, cx| {
                                        if !this.fx_collapsed.remove(key.as_str()) {
                                            this.fx_collapsed.insert(key);
                                        }
                                        cx.notify();
                                    });
                                })
                                .child(if fx_open { "▾" } else { "▸" }),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("effect_toggle_{}", effect.id)))
                                .test_support()
                                .cursor_pointer()
                                .w(px(14.))
                                .h(px(14.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(if effect.enabled {
                                    cx.theme().foreground
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_toggle.update(cx, |s, cx| {
                                        let _ = s.toggle_effect_enabled(&eff_id_toggle);
                                        cx.notify();
                                    });
                                })
                                .child(if effect.enabled {
                                    icon_box(IconName::Eye)
                                } else {
                                    icon_box(IconName::EyeOff)
                                }),
                        )
                        .child(
                            div()
                                .font_semibold()
                                .text_color(if effect.enabled {
                                    cx.theme().foreground
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .child(effect.name.clone()),
                        )
                        .children(if has_any_modifier {
                            Some(
                                div()
                                    .id(SharedString::from(format!(
                                        "effect_graph_badge_{}",
                                        effect.id
                                    )))
                                    .test_support()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(rgba(0x9a9aa220))
                                    .border_1()
                                    .border_color(ae::haze())
                                    .text_color(ae::haze())
                                    .text_xs()
                                    .font_medium()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(icon_box(IconName::Workflow))
                                    .child("Graph"),
                            )
                        } else {
                            None
                        }),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("effect_delete_{}", effect.id)))
                        .test_support()
                        .cursor_pointer()
                        .w(px(14.))
                        .h(px(14.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(cx.theme().muted_foreground)
                        .hover(|s| s.text_color(ae::danger()))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_del.update(cx, |s, cx| {
                                let _ = s.remove_effect_from_selected_layer(&eff_id_del);
                                cx.notify();
                            });
                        })
                        .child(icon_box(IconName::Trash)),
                );

            match &effect.effect_type {
                // Fully declarative arms: every parameter renders from its
                // declaration (no per-effect UI). Custom arms below keep
                // only their bespoke parts (pickers, editors, gradients).
                EffectType::GaussianBlur { .. }
                | EffectType::BrightnessContrast { .. }
                | EffectType::OuterGlow { .. } => {
                    for decl in effect.declarations() {
                        effect_box = effect_box.child(crate::widgets::widget_for_decl(
                            crate::widgets::WidgetForDeclArgs {
                                state: state,
                                panel: panel_entity,
                                layer_id: &layer.id,
                                eff_id: &eff_id,
                                decl: &decl,
                                wheels: wheels,
                                enums: enums,
                                cx: cx,
                            },
                        ));
                    }
                }
                EffectType::Tint {
                    map_black,
                    map_white,
                    ..
                } => {
                    let mb = map_black.value;
                    let mw = map_white.value;
                    let mb_hex = format!(
                        "#{:02X}{:02X}{:02X}",
                        (mb.r * 255.0) as u8,
                        (mb.g * 255.0) as u8,
                        (mb.b * 255.0) as u8
                    );
                    let mw_hex = format!(
                        "#{:02X}{:02X}{:02X}",
                        (mw.r * 255.0) as u8,
                        (mw.g * 255.0) as u8,
                        (mw.b * 255.0) as u8
                    );

                    // Expandable reference-styled editors, zero presets.
                    let mut tint_stack = v_flex().gap_1p5();
                    for (ed, label, color, hex, swatch_id, toggle_id, eid) in [
                        (
                            &tint_black_color_picker,
                            "Map Black",
                            mb,
                            mb_hex.as_str(),
                            "tint_black_swatch",
                            "tint_black_color_wheel",
                            "tint_black",
                        ),
                        (
                            &tint_white_color_picker,
                            "Map White",
                            mw,
                            mw_hex.as_str(),
                            "tint_white_swatch",
                            "tint_white_color_wheel",
                            "tint_white",
                        ),
                    ] {
                        let open = ed.read(cx).expanded;
                        let ed_toggle: Entity<InspectorColorPicker> = (**ed).clone();
                        let ed_render: Entity<InspectorColorPicker> = (**ed).clone();
                        tint_stack = tint_stack.child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .text_xs()
                                .border_b_1()
                                .border_color(cx.theme().border)
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(label),
                                        )
                                        .child(
                                            div()
                                                .id(swatch_id)
                                                .test_support()
                                                .w(px(20.))
                                                .h(px(14.))
                                                .rounded_sm()
                                                .border_1()
                                                .border_color(cx.theme().border)
                                                .bg(Rgba {
                                                    r: color.r,
                                                    g: color.g,
                                                    b: color.b,
                                                    a: color.a,
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().foreground)
                                                .child(hex.to_string()),
                                        )
                                        .children(fx_color_modify_pill(
                                            state, &layer.id, &eff_id, eid, cx,
                                        ))
                                        .child(
                                            div()
                                                .id(toggle_id)
                                                .test_support()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .text_xs()
                                                .text_color(if open {
                                                    cx.theme().accent_foreground
                                                } else {
                                                    cx.theme().muted_foreground
                                                })
                                                .bg(if open {
                                                    cx.theme().accent
                                                } else {
                                                    cx.theme().muted
                                                })
                                                .child(if open { "Close" } else { "Edit" })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |_event, window, cx| {
                                                        ed_toggle.update(cx, |this, cx| {
                                                            this.set_expanded(!open, color);
                                                            cx.notify();
                                                        });
                                                        if !open {
                                                            InspectorColorPicker::sync_inputs(
                                                                &ed_toggle, None, window, cx,
                                                            );
                                                        }
                                                    },
                                                ),
                                        ),
                                ),
                        );
                        if open {
                            tint_stack =
                                tint_stack.child(crate::color_editor::render_color_editor(
                                    &ed_render,
                                    eid,
                                    color,
                                    panel_entity,
                                    cx,
                                ));
                        }
                    }
                    effect_box = effect_box.child(tint_stack);
                    // Amount rides the declaration (scalar widget); the
                    // bespoke rows above keep the fixed Black/White editors.
                    for decl in effect.declarations() {
                        if decl.is_scalar() {
                            effect_box = effect_box.child(crate::widgets::widget_for_decl(
                                crate::widgets::WidgetForDeclArgs {
                                    state: state,
                                    panel: panel_entity,
                                    layer_id: &layer.id,
                                    eff_id: &eff_id,
                                    decl: &decl,
                                    wheels: wheels,
                                    enums: enums,
                                    cx: cx,
                                },
                            ));
                        }
                    }
                }
                EffectType::Invert { .. } => {
                    // Fully declarative: the amount row renders from its
                    // declaration (scalar widget).
                    for decl in effect.declarations() {
                        effect_box = effect_box.child(crate::widgets::widget_for_decl(
                            crate::widgets::WidgetForDeclArgs {
                                state: state,
                                panel: panel_entity,
                                layer_id: &layer.id,
                                eff_id: &eff_id,
                                decl: &decl,
                                wheels: wheels,
                                enums: enums,
                                cx: cx,
                            },
                        ));
                    }
                }
                EffectType::DropShadow { color, .. } => {
                    let sc = color.value;
                    let sc_hex = format!(
                        "#{:02X}{:02X}{:02X}",
                        (sc.r * 255.0) as u8,
                        (sc.g * 255.0) as u8,
                        (sc.b * 255.0) as u8
                    );
                    let open = shadow_color_picker.read(cx).expanded;
                    let ed_toggle = shadow_color_picker.clone();
                    let ed_render = shadow_color_picker.clone();
                    effect_box = effect_box.child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Color"),
                                    )
                                    .child(
                                        div()
                                            .id("shadow_color_swatch")
                                            .test_support()
                                            .w(px(20.))
                                            .h(px(14.))
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(cx.theme().border)
                                            .bg(Rgba {
                                                r: sc.r,
                                                g: sc.g,
                                                b: sc.b,
                                                a: sc.a,
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().foreground)
                                            .child(sc_hex),
                                    )
                                    .children(fx_color_modify_pill(
                                        state, &layer.id, &eff_id, "color", cx,
                                    ))
                                    .child(
                                        div()
                                            .id("shadow_color_wheel")
                                            .test_support()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(if open {
                                                cx.theme().accent_foreground
                                            } else {
                                                cx.theme().muted_foreground
                                            })
                                            .bg(if open {
                                                cx.theme().accent
                                            } else {
                                                cx.theme().muted
                                            })
                                            .child(if open { "Close" } else { "Edit" })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                move |_event, window, cx| {
                                                    ed_toggle.update(cx, |this, cx| {
                                                        this.set_expanded(!open, sc);
                                                        cx.notify();
                                                    });
                                                    if !open {
                                                        InspectorColorPicker::sync_inputs(
                                                            &ed_toggle, None, window, cx,
                                                        );
                                                    }
                                                },
                                            ),
                                    ),
                            ),
                    );
                    if open {
                        effect_box = effect_box.child(crate::color_editor::render_color_editor(
                            &ed_render,
                            "shadow_color",
                            sc,
                            panel_entity,
                            cx,
                        ));
                    }
                    // Distance / Angle / Softness / Opacity ride their
                    // declarations (scalar widgets); the bespoke Color row
                    // above keeps the fixed shadow picker.
                    for decl in effect.declarations() {
                        if decl.is_scalar() {
                            effect_box = effect_box.child(crate::widgets::widget_for_decl(
                                crate::widgets::WidgetForDeclArgs {
                                    state: state,
                                    panel: panel_entity,
                                    layer_id: &layer.id,
                                    eff_id: &eff_id,
                                    decl: &decl,
                                    wheels: wheels,
                                    enums: enums,
                                    cx: cx,
                                },
                            ));
                        }
                    }
                }
                EffectType::GlslShader { code, .. } => {
                    let code_preview = if code.len() > 60 {
                        format!("{}...", &code[..60])
                    } else {
                        code.clone()
                    };

                    let mut presets_bar = h_flex().gap_1().items_center().flex_wrap();
                    for (p_name, p_code) in EditorState::GLSL_PRESETS {
                        let s_preset = state.clone();
                        let eff_id_preset = eff_id.clone();
                        let p_name_str = *p_name;
                        let p_code_str = (*p_code).to_string();
                        presets_bar = presets_bar.child(
                            div()
                                .cursor_pointer()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .bg(cx.theme().muted)
                                .hover(|s| {
                                    s.bg(cx.theme().accent)
                                        .text_color(cx.theme().accent_foreground)
                                })
                                .text_xs()
                                .child(p_name_str)
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    let c = p_code_str.clone();
                                    let id = eff_id_preset.clone();
                                    s_preset.update(cx, |s, cx| {
                                        let _ = s.set_glsl_code(&id, c);
                                        cx.notify();
                                    });
                                }),
                        );
                    }

                    // P1..P4 ride their declarations (scalar widgets); the
                    // code editor below stays bespoke.
                    for decl in effect.declarations() {
                        effect_box = effect_box.child(crate::widgets::widget_for_decl(
                            crate::widgets::WidgetForDeclArgs {
                                state: state,
                                panel: panel_entity,
                                layer_id: &layer.id,
                                eff_id: &eff_id,
                                decl: &decl,
                                wheels: wheels,
                                enums: enums,
                                cx: cx,
                            },
                        ));
                    }
                    effect_box = effect_box.child(
                        v_flex()
                            .gap_1()
                            .mt_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Presets:"),
                            )
                            .child(presets_bar)
                            .child(
                                div()
                                    .id("glsl_code_preview")
                                    .test_support()
                                    .p_1p5()
                                    .rounded_sm()
                                    .bg(cx.theme().muted)
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .overflow_y_scroll()
                                    .max_h(px(160.))
                                    .child(code_preview),
                            ),
                    );
                }
                EffectType::ShaderLab {
                    source: _,
                    params,
                    values,
                    compile_error,
                } => {
                    // Resolved live values (overrides win over defaults).
                    let resolved: HashMap<&str, &ShaderParamValue> = params
                        .iter()
                        .map(|p| (p.name.as_str(), values.get(&p.name).unwrap_or(&p.default)))
                        .collect();

                    // Status: last-good source always runs; errors show here.
                    let status_row: AnyElement = match compile_error {
                        Some(err) => v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(ae::danger())
                                    .child("● Apply failed — previous shader still active"),
                            )
                            .child(div().text_xs().text_color(ae::danger()).child(err.clone()))
                            .into_any_element(),
                        None => div()
                            .text_xs()
                            .text_color(ae::text())
                            .child(format!(
                                "● Ready — {} param{} · GPU validated",
                                params.len(),
                                if params.len() == 1 { "" } else { "s" }
                            ))
                            .into_any_element(),
                    };
                    effect_box = effect_box.child(status_row);

                    // Auto-generated parameter UI, grouped into nested
                    // collapsibles (AE-style twirl-downs). Params without a
                    // declared group render flat; grouped params collapse.
                    let mut groups: Vec<(Option<String>, Vec<AnyElement>)> = Vec::new();
                    for param in params {
                        let gname = param.group.clone();
                        if groups.last().map(|(n, _)| n != &gname).unwrap_or(true) {
                            groups.push((gname, Vec::new()));
                        }
                        let slot = match groups.last_mut() {
                            Some(s) => s,
                            None => continue,
                        };
                        let pname = param.name.clone();
                        let plabel = param.label.clone();
                        let eff_key = eff_id.clone();
                        let row: AnyElement = match param.param_type.widget_kind() {
                            project::widget::WidgetKind::Slider
                            | project::widget::WidgetKind::Integer
                            | project::widget::WidgetKind::Angle => {
                                let cur = match resolved.get(pname.as_str()) {
                                    Some(ShaderParamValue::Int(v)) => format!("{v}"),
                                    Some(v) => v.display(),
                                    None => String::new(),
                                };
                                let unit = if matches!(
                                    param.param_type,
                                    project::shader::ShaderParamType::Angle
                                ) {
                                    "°"
                                } else {
                                    ""
                                };
                                crate::widgets::widget_scalar(crate::widgets::WidgetScalarArgs {
                                    state: state,
                                    panel: panel_entity,
                                    layer_id: &layer.id,
                                    eff_id: &eff_key,
                                    field: &pname,
                                    label: &format!("{plabel}{unit}"),
                                    display: cur,
                                    step: param.step.unwrap_or(0.05),
                                    mult100: 100.0,
                                    animated: false,
                                    commit: crate::widgets::ScalarCommit::ShaderLab,
                                    id_prefix: "",
                                    cx: cx,
                                })
                            }
                            project::widget::WidgetKind::Checkbox => {
                                let on = matches!(
                                    resolved.get(pname.as_str()),
                                    Some(ShaderParamValue::Bool(true))
                                );
                                let s_t = state.clone();
                                let eid = eff_key.clone();
                                let pn = pname.clone();
                                crate::widgets::widget_bool(
                                    &plabel,
                                    on,
                                    format!("shader_bool_{eff_key}_{pname}"),
                                    &format!("Toggle {plabel}"),
                                    move |next: bool, cx: &mut App| {
                                        let (eid, pn) = (eid.clone(), pn.clone());
                                        s_t.update(cx, |s, cx| {
                                            let _ = s.set_shaderlab_param(
                                                &eid,
                                                &pn,
                                                if next { 1.0 } else { 0.0 },
                                            );
                                            cx.notify();
                                        });
                                    },
                                    None,
                                    cx,
                                )
                            }
                            project::widget::WidgetKind::Dropdown => {
                                crate::widgets::widget_dropdown(
                                    &eff_key,
                                    &pname,
                                    &plabel,
                                    selects.get(&(eff_key.clone(), pname.clone())),
                                    cx,
                                )
                            }
                            project::widget::WidgetKind::Vec2
                            | project::widget::WidgetKind::Vec3
                            | project::widget::WidgetKind::Vec4
                            | project::widget::WidgetKind::Color => {
                                let (count, tags): (usize, &[&str]) = match &param.param_type {
                                    project::shader::ShaderParamType::Vec2 => (2, &["X", "Y"]),
                                    project::shader::ShaderParamType::Vec3 => (3, &["X", "Y", "Z"]),
                                    project::shader::ShaderParamType::Vec4 => {
                                        (4, &["X", "Y", "Z", "W"])
                                    }
                                    _ => (4, &["R", "G", "B", "A"]),
                                };
                                let mut values = vec![0.0f32; count];
                                for (i, slot) in values.iter_mut().enumerate().take(count) {
                                    *slot = match resolved.get(pname.as_str()) {
                                        Some(ShaderParamValue::Vec2(a)) => {
                                            a.get(i).copied().unwrap_or(0.0)
                                        }
                                        Some(ShaderParamValue::Vec3(a)) => {
                                            a.get(i).copied().unwrap_or(0.0)
                                        }
                                        Some(ShaderParamValue::Vec4(a)) => {
                                            a.get(i).copied().unwrap_or(0.0)
                                        }
                                        Some(ShaderParamValue::Color(c)) => {
                                            [c.r, c.g, c.b, c.a].get(i).copied().unwrap_or(0.0)
                                        }
                                        Some(ShaderParamValue::Float(v)) => *v,
                                        _ => 0.0,
                                    };
                                }
                                crate::widgets::widget_vec(crate::widgets::WidgetVecArgs {
                                    state: state,
                                    panel: panel_entity,
                                    eff_id: &eff_key,
                                    field: &pname,
                                    label: &plabel,
                                    tags: tags,
                                    values: &values,
                                    linked: ui.vec_link.contains(&format!("{eff_key}:{pname}")),
                                    cx: cx,
                                })
                            }
                            // Slider-family fallthrough is handled above;
                            // unmapped kinds render nothing.
                            _ => div().into_any_element(),
                        };
                        slot.1.push(row);
                    }

                    // Emit groups: declared groups become nested collapsibles,
                    // ungrouped params stay flat.
                    for (gname, rows) in groups {
                        let rows_body = v_flex().gap_1p5().children(rows).into_any_element();
                        match gname {
                            None => effect_box = effect_box.child(rows_body),
                            Some(g) => {
                                let gkey = format!("{eff_id}:{g}");
                                let gopen = !group_collapsed.contains(&gkey);
                                let p_grp = panel_entity.clone();
                                let gkey_t = gkey.clone();
                                let gtitle = div()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                                    .child(g.clone())
                                    .into_any_element();
                                effect_box = effect_box.child(nested_group(
                                    SharedString::from(format!("shader_group_{gkey}")),
                                    gtitle,
                                    gopen,
                                    move |cx| {
                                        let key = gkey_t.clone();
                                        p_grp.update(cx, |this, cx| {
                                            if !this.fx_group_collapsed.remove(key.as_str()) {
                                                this.fx_group_collapsed.insert(key);
                                            }
                                            cx.notify();
                                        });
                                    },
                                    rows_body,
                                ));
                            }
                        }
                    }

                    // Edit Shader toggle.
                    let p_ed = panel_entity.clone();
                    let eid_ed = eff_id.clone();
                    let editor_open = shader_editor_open.as_deref() == Some(eff_id.as_str());
                    effect_box = effect_box.child(
                        div()
                            .id(SharedString::from(format!("shader_edit_toggle_{eff_id}")))
                            .test_support()
                            .cursor_pointer()
                            .mt_1()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .font_medium()
                            .bg(if editor_open {
                                cx.theme().primary
                            } else {
                                cx.theme().muted
                            })
                            .text_color(if editor_open {
                                cx.theme().primary_foreground
                            } else {
                                cx.theme().foreground
                            })
                            .hover(|s| s.opacity(0.9))
                            .text_center()
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                p_ed.update(cx, |this, cx| {
                                    if this.shader_editor_open.as_deref() == Some(eid_ed.as_str()) {
                                        this.shader_editor_open = None;
                                    } else {
                                        this.shader_editor_open = Some(eid_ed.clone());
                                    }
                                    cx.notify();
                                });
                            })
                            .child(if editor_open {
                                "Close Shader Editor"
                            } else {
                                "Edit Shader"
                            }),
                    );

                    if editor_open {
                        if let Some(ed) = shader_editor.as_ref() {
                            let s_apply = state.clone();
                            let eid_apply = eff_id.clone();
                            let ed_apply = ed.clone();
                            let s_export = state.clone();
                            let eid_export = eff_id.clone();
                            let s_import = state.clone();
                            let eid_import = eff_id.clone();
                            effect_box = effect_box
                                .child(
                                    div()
                                        .id(SharedString::from(format!("shader_editor_box_{eff_id}")))
                                        .test_support()
                                        .mt_1()
                                        .max_h(px(280.))
                                        .overflow_y_scroll()
                                        .border_1()
                                        .border_color(cx.theme().border)
                                        .rounded_sm()
                                        .child(
                                            Textarea::new(ed)
                                                .h(px(220.))
                                                .bordered(true),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .mt_1()
                                        .gap_1p5()
                                        .items_center()
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("shader_apply_{eff_id}")))
                                                .test_support()
                                                .cursor_pointer()
                                                .px_2()
                                                .py_1()
                                                .rounded_sm()
                                                .text_xs()
                                                .font_semibold()
                                                .bg(cx.theme().primary)
                                                .text_color(cx.theme().primary_foreground)
                                                .hover(|s| s.opacity(0.9))
                                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                    let src = ed_apply.read(cx).value().to_string();
                                                    s_apply.update(cx, |s, cx| {
                                                        let _ = s.apply_shader_source(&eid_apply, &src);
                                                        cx.notify();
                                                    });
                                                })
                                                .child("Apply"),
                                        )
                                        .child(
                                            div()
                                                .cursor_pointer()
                                                .px_2()
                                                .py_1()
                                                .rounded_sm()
                                                .text_xs()
                                                .bg(cx.theme().muted)
                                                .text_color(cx.theme().foreground)
                                                .hover(|s| s.bg(cx.theme().accent))
                                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                    let s_exp = s_export.clone();
                                                    let eid_exp = eid_export.clone();
                                                    let src_now = s_exp.read(cx)
                                                        .selected_layer()
                                                        .and_then(|l| l.get_effect(&eid_exp))
                                                        .and_then(|e| e.shader_source().map(str::to_string))
                                                        .unwrap_or_default();
                                                    cx.spawn(|cx: &mut AsyncApp| {
                                                        let cx = cx.clone();
                                                        async move {
                                                            let (tx, rx) = std::sync::mpsc::channel();
                                                            let _ = std::thread::Builder::new()
                                                                .name("shader-export-worker".to_string())
                                                                .stack_size(8 * 1024 * 1024)
                                                                .spawn(move || {
                                                                    let file = rfd::FileDialog::new()
                                                                        .add_filter("GLSL Shader", &["glsl"])
                                                                        .set_file_name("effect.glsl")
                                                                        .save_file();
                                                                    let _ = tx.send(file);
                                                                });
                                                            if let Ok(Some(path)) = rx.recv() {
                                                                let _ = std::fs::write(&path, &src_now);
                                                                let _ = cx;
                                                            }
                                                        }
                                                    }).detach();
                                                })
                                                .child("Export"),
                                        )
                                        .child(
                                            div()
                                                .cursor_pointer()
                                                .px_2()
                                                .py_1()
                                                .rounded_sm()
                                                .text_xs()
                                                .bg(cx.theme().muted)
                                                .text_color(cx.theme().foreground)
                                                .hover(|s| s.bg(cx.theme().accent))
                                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                    let s_imp = s_import.clone();
                                                    let eid_imp = eid_import.clone();
                                                    cx.spawn(|cx: &mut AsyncApp| {
                                                        let cx = cx.clone();
                                                        async move {
                                                            let (tx, rx) = std::sync::mpsc::channel();
                                                            let _ = std::thread::Builder::new()
                                                                .name("shader-import-worker".to_string())
                                                                .stack_size(8 * 1024 * 1024)
                                                                .spawn(move || {
                                                                    let file = rfd::FileDialog::new()
                                                                        .add_filter("GLSL Shader", &["glsl", "txt"])
                                                                        .pick_file();
                                                                    let _ = tx.send(file);
                                                                });
                                                            if let Ok(Some(path)) = rx.recv() {
                                                                if let Ok(src) = std::fs::read_to_string(&path) {
                                                                    cx.update(|cx| {
                                                                        s_imp.update(cx, |s, cx| {
                                                                            let _ = s.apply_shader_source(&eid_imp, &src);
                                                                            cx.notify();
                                                                        });
                                                                    });
                                                                }
                                                            }
                                                        }
                                                    }).detach();
                                                })
                                                .child("Import"),
                                        ),
                                );
                            // Preset snippets (validate on the way in).
                            let mut preset_row =
                                h_flex().mt_1().gap_1p5().items_center().flex_wrap();
                            for (pname, psrc) in [
                                ("Grade", shader_presets::GRADE),
                                ("Vignette", shader_presets::VIGNETTE),
                                ("Scanlines", shader_presets::SCANLINES),
                                ("Duotone", shader_presets::DUOTONE),
                            ] {
                                let s_pre = state.clone();
                                let eid_pre = eff_id.clone();
                                let psrc = psrc.to_string();
                                preset_row = preset_row.child(
                                    div()
                                        .cursor_pointer()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(cx.theme().muted)
                                        .hover(|s| {
                                            s.bg(cx.theme().accent)
                                                .text_color(cx.theme().accent_foreground)
                                        })
                                        .text_xs()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            move |_event, _window, cx| {
                                                let c = psrc.clone();
                                                s_pre.update(cx, |s, cx| {
                                                    let _ = s.apply_shader_source(&eid_pre, &c);
                                                    cx.notify();
                                                });
                                            },
                                        )
                                        .child(pname),
                                );
                            }
                            effect_box = effect_box.child(preset_row);
                        }
                    }
                }
                EffectType::DisplacementMap { .. } => {
                    for decl in effect.declarations() {
                        effect_box = effect_box.child(crate::widgets::widget_for_decl(
                            crate::widgets::WidgetForDeclArgs {
                                state: state,
                                panel: panel_entity,
                                layer_id: &layer.id,
                                eff_id: &eff_id,
                                decl: &decl,
                                wheels: wheels,
                                enums: enums,
                                cx: cx,
                            },
                        ));
                    }
                }
                EffectType::ChromaKey { key_color, .. } => {
                    let kc = key_color.value;
                    let ck_hex = format!(
                        "#{:02X}{:02X}{:02X}",
                        (kc.r * 255.0) as u8,
                        (kc.g * 255.0) as u8,
                        (kc.b * 255.0) as u8
                    );
                    let open = chroma_color_picker.read(cx).expanded;
                    let ed_toggle = chroma_color_picker.clone();
                    let ed_render = chroma_color_picker.clone();

                    effect_box = effect_box.child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Key Color"),
                                    )
                                    .child(
                                        div()
                                            .id("chroma_color_swatch")
                                            .test_support()
                                            .w(px(20.))
                                            .h(px(14.))
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(cx.theme().border)
                                            .bg(Rgba {
                                                r: kc.r,
                                                g: kc.g,
                                                b: kc.b,
                                                a: kc.a,
                                            }),
                                    )
                                    .child(
                                        div()
                                            .id("chroma_color_hex")
                                            .test_support()
                                            .text_xs()
                                            .text_color(cx.theme().foreground)
                                            .child(ck_hex),
                                    )
                                    .children(fx_color_modify_pill(
                                        state,
                                        &layer.id,
                                        &eff_id,
                                        "key_color",
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .id("chroma_color_wheel")
                                            .test_support()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(if open {
                                                cx.theme().accent_foreground
                                            } else {
                                                cx.theme().muted_foreground
                                            })
                                            .bg(if open {
                                                cx.theme().accent
                                            } else {
                                                cx.theme().muted
                                            })
                                            .child(if open { "Close" } else { "Edit" })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                move |_event, window, cx| {
                                                    ed_toggle.update(cx, |this, cx| {
                                                        this.set_expanded(!open, kc);
                                                        cx.notify();
                                                    });
                                                    if !open {
                                                        InspectorColorPicker::sync_inputs(
                                                            &ed_toggle, None, window, cx,
                                                        );
                                                    }
                                                },
                                            ),
                                    ),
                            ),
                    );
                    if open {
                        effect_box = effect_box.child(crate::color_editor::render_color_editor(
                            &ed_render,
                            "chroma_color",
                            kc,
                            panel_entity,
                            cx,
                        ));
                    }
                    // Tolerance / Feather ride their declarations (scalar
                    // widgets); the bespoke Key Color row above keeps the
                    // fixed chroma picker.
                    for decl in effect.declarations() {
                        if decl.is_scalar() {
                            effect_box = effect_box.child(crate::widgets::widget_for_decl(
                                crate::widgets::WidgetForDeclArgs {
                                    state: state,
                                    panel: panel_entity,
                                    layer_id: &layer.id,
                                    eff_id: &eff_id,
                                    decl: &decl,
                                    wheels: wheels,
                                    enums: enums,
                                    cx: cx,
                                },
                            ));
                        }
                    }
                }
                EffectType::LumaKey { .. } => {
                    // Fully declarative: both rows render from declarations.
                    for decl in effect.declarations() {
                        effect_box = effect_box.child(crate::widgets::widget_for_decl(
                            crate::widgets::WidgetForDeclArgs {
                                state: state,
                                panel: panel_entity,
                                layer_id: &layer.id,
                                eff_id: &eff_id,
                                decl: &decl,
                                wheels: wheels,
                                enums: enums,
                                cx: cx,
                            },
                        ));
                    }
                }
                EffectType::NoiseGenerator { .. } => {
                    // Amount + monochrome checkbox ride their declarations.
                    for decl in effect.declarations() {
                        effect_box = effect_box.child(crate::widgets::widget_for_decl(
                            crate::widgets::WidgetForDeclArgs {
                                state: state,
                                panel: panel_entity,
                                layer_id: &layer.id,
                                eff_id: &eff_id,
                                decl: &decl,
                                wheels: wheels,
                                enums: enums,
                                cx: cx,
                            },
                        ));
                    }
                }
                EffectType::Checkerboard { .. } => {
                    // Swatches + size ride their declarations.
                    for decl in effect.declarations() {
                        effect_box = effect_box.child(crate::widgets::widget_for_decl(
                            crate::widgets::WidgetForDeclArgs {
                                state: state,
                                panel: panel_entity,
                                layer_id: &layer.id,
                                eff_id: &eff_id,
                                decl: &decl,
                                wheels: wheels,
                                enums: enums,
                                cx: cx,
                            },
                        ));
                    }
                }
                EffectType::Curves { curve } => {
                    // Master tone curve editor (linear identity when empty).
                    let key = format!("effect_curve_{eff_id}");
                    let sel = ui.curve_selected.get(&key).copied().unwrap_or(0);
                    effect_box = effect_box.child(crate::widgets::curve_editor(
                        crate::widgets::CurveEditorArgs {
                            state: state,
                            panel_entity: panel_entity,
                            key: &key,
                            target: CurveTarget::EffectCurve {
                                layer_id: layer.id.clone(),
                                eff_id: eff_id.clone(),
                            },
                            points: curve,
                            selected: sel,
                            spec: crate::widgets::CurveSpec::TONE,
                            cx: cx,
                        },
                    ));
                }
                EffectType::GradientRamp { .. } => {
                    // N-stop gradient editor over the ramp stops (bar,
                    // draggable diamonds, wheel, reverse, presets) + angle row.
                    let decls = effect.declarations();
                    let find = |f: &str| decls.iter().find(|d| d.field == f).cloned();
                    let stops = effect.effect_type.gradient_ramp_stops().unwrap_or_else(|| {
                        vec![
                            project::GradientStop::new(0.0, Color::BLACK),
                            project::GradientStop::new(1.0, Color::WHITE),
                        ]
                    });
                    effect_box = effect_box.child(crate::widgets::widget_gradient(
                        crate::widgets::WidgetGradientArgs {
                            state: state,
                            panel: panel_entity,
                            layer_id: &layer.id,
                            eff_id: &eff_id,
                            stops: stops,
                            sel: ui.gradient_stop.get(&eff_id).copied().unwrap_or(0),
                            wheels: wheels,
                            cx: cx,
                        },
                    ));
                    if let Some(angle) = find("angle") {
                        effect_box = effect_box.child(crate::widgets::widget_for_decl(
                            crate::widgets::WidgetForDeclArgs {
                                state: state,
                                panel: panel_entity,
                                layer_id: &layer.id,
                                eff_id: &eff_id,
                                decl: &angle,
                                wheels: wheels,
                                enums: enums,
                                cx: cx,
                            },
                        ));
                    }
                    // Animatable radial geometry + dither + fill-alpha
                    // share the generic row.
                    for f in &["center_x", "center_y", "radius", "dither", "fill_alpha"] {
                        if let Some(decl) = find(f) {
                            effect_box = effect_box.child(crate::widgets::widget_for_decl(
                                crate::widgets::WidgetForDeclArgs {
                                    state: state,
                                    panel: panel_entity,
                                    layer_id: &layer.id,
                                    eff_id: &eff_id,
                                    decl: &decl,
                                    wheels: wheels,
                                    enums: enums,
                                    cx: cx,
                                },
                            ));
                        }
                    }
                }
                EffectType::TextSplitAnimator { .. } => {
                    let decls = effect.declarations();
                    let find_decl = |f: &str| decls.iter().find(|d| d.field == f);

                    // Group styling helper
                    let render_group_header = |title: &str| {
                        h_flex()
                            .items_center()
                            .pt_1()
                            .pb_0p5()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().primary)
                            .child(format!("[ {} ]", title))
                    };

                    // 1. [ SPLIT ENGINE ]
                    effect_box = effect_box.child(render_group_header("SPLIT ENGINE"));
                    for f in &["split_by", "order", "random_seed"] {
                        if let Some(d) = find_decl(f) {
                            effect_box = effect_box.child(crate::widgets::widget_for_decl(
                                crate::widgets::WidgetForDeclArgs {
                                    state: state,
                                    panel: panel_entity,
                                    layer_id: &layer.id,
                                    eff_id: &eff_id,
                                    decl: d,
                                    wheels: wheels,
                                    enums: enums,
                                    cx: cx,
                                },
                            ));
                        }
                    }

                    // 2. [ TIMING & RANGE ]
                    effect_box = effect_box.child(render_group_header("TIMING & RANGE"));
                    for f in &["progress", "spread", "lock_layout", "easing"] {
                        if let Some(d) = find_decl(f) {
                            effect_box = effect_box.child(crate::widgets::widget_for_decl(
                                crate::widgets::WidgetForDeclArgs {
                                    state: state,
                                    panel: panel_entity,
                                    layer_id: &layer.id,
                                    eff_id: &eff_id,
                                    decl: d,
                                    wheels: wheels,
                                    enums: enums,
                                    cx: cx,
                                },
                            ));
                        }
                    }

                    // 3. [ 2D TRANSFORM OFFSETS ]
                    effect_box = effect_box.child(render_group_header("2D TRANSFORM OFFSETS"));
                    for f in &["position_x", "position_y", "rotation", "opacity"] {
                        if let Some(d) = find_decl(f) {
                            effect_box = effect_box.child(crate::widgets::widget_for_decl(
                                crate::widgets::WidgetForDeclArgs {
                                    state: state,
                                    panel: panel_entity,
                                    layer_id: &layer.id,
                                    eff_id: &eff_id,
                                    decl: d,
                                    wheels: wheels,
                                    enums: enums,
                                    cx: cx,
                                },
                            ));
                        }
                    }

                    // 4. [ ALIGNMENT ]
                    effect_box = effect_box.child(render_group_header("ALIGNMENT"));
                    for f in &["anchor_x", "anchor_y"] {
                        if let Some(d) = find_decl(f) {
                            effect_box = effect_box.child(crate::widgets::widget_for_decl(
                                crate::widgets::WidgetForDeclArgs {
                                    state: state,
                                    panel: panel_entity,
                                    layer_id: &layer.id,
                                    eff_id: &eff_id,
                                    decl: d,
                                    wheels: wheels,
                                    enums: enums,
                                    cx: cx,
                                },
                            ));
                        }
                    }
                }
                EffectType::Perspective { .. }
                | EffectType::TextOutline { .. }
                | EffectType::TextBevel { .. }
                | EffectType::Bloom { .. }
                | EffectType::Tiler { .. }
                | EffectType::SwapColor { .. }
                | EffectType::Warp { .. }
                | EffectType::Exposure { .. }
                | EffectType::Vibrance { .. }
                | EffectType::Levels { .. }
                | EffectType::HueSaturation { .. }
                | EffectType::Sharpen { .. }
                | EffectType::Vignette { .. }
                | EffectType::CelShading { .. }
                | EffectType::OilPaint { .. }
                | EffectType::MatchColor { .. }
                | EffectType::MatchLight { .. }
                | EffectType::InnerGlow { .. }
                | EffectType::Dither { .. }
                | EffectType::RimLight { .. }
                | EffectType::TrimPath { .. }
                | EffectType::SinePath { .. }
                | EffectType::InstancePath { .. } => {
                    // Match Color/Light prepend a reference-layer chip row
                    // (layer list is dynamic; declarations stay static).
                    if let EffectType::MatchColor {
                        reference_layer, ..
                    }
                    | EffectType::MatchLight {
                        reference_layer, ..
                    } = &effect.effect_type
                    {
                        let current = reference_layer.clone();
                        let others: Vec<(String, String)> = state
                            .read(cx)
                            .active_composition()
                            .map(|c| {
                                c.layers
                                    .iter()
                                    .filter(|l| l.id != layer.id)
                                    .map(|l| (l.id.clone(), l.name.clone()))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let mut chips = h_flex().gap_1().items_center().flex_wrap();
                        let s_none = state.clone();
                        let lid_none = layer.id.clone();
                        let eid_none = eff_id.clone();
                        chips = chips.child(
                            div()
                                .id(SharedString::from(format!("match_ref_none_{eff_id}")))
                                .test_support()
                                .cursor_pointer()
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .text_xs()
                                .bg(if current.is_empty() {
                                    cx.theme().accent
                                } else {
                                    cx.theme().muted
                                })
                                .text_color(if current.is_empty() {
                                    cx.theme().accent_foreground
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_none.update(cx, |s, cx| {
                                        let _ = s.set_match_reference(&lid_none, &eid_none, "");
                                        cx.notify();
                                    });
                                })
                                .child("None"),
                        );
                        for (oid, oname) in others {
                            let s_c = state.clone();
                            let lid_c = layer.id.clone();
                            let eid_c = eff_id.clone();
                            let sel = current == oid;
                            chips = chips.child(
                                div()
                                    .id(SharedString::from(format!("match_ref_{eff_id}_{oid}")))
                                    .test_support()
                                    .cursor_pointer()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_sm()
                                    .text_xs()
                                    .bg(if sel {
                                        cx.theme().accent
                                    } else {
                                        cx.theme().muted
                                    })
                                    .text_color(if sel {
                                        cx.theme().accent_foreground
                                    } else {
                                        cx.theme().muted_foreground
                                    })
                                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                        let oid_c = oid.clone();
                                        s_c.update(cx, |s, cx| {
                                            let _ = s.set_match_reference(&lid_c, &eid_c, &oid_c);
                                            cx.notify();
                                        });
                                    })
                                    .child(oname),
                            );
                        }
                        effect_box = effect_box.child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("Reference"),
                                )
                                .child(chips),
                        );
                    }
                    for decl in effect.declarations() {
                        effect_box = effect_box.child(crate::widgets::widget_for_decl(
                            crate::widgets::WidgetForDeclArgs {
                                state: state,
                                panel: panel_entity,
                                layer_id: &layer.id,
                                eff_id: &eff_id,
                                decl: &decl,
                                wheels: wheels,
                                enums: enums,
                                cx: cx,
                            },
                        ));
                    }
                }
                // Puppet Warp renders its declarations plus a placement
                // hint (pins live in the viewport overlay; an empty pin
                // list would otherwise show nothing at all).
                EffectType::Puppet { .. } => {
                    effect_box = effect_box.child(
                        div()
                            .id(SharedString::from(format!("puppet_hint_{eff_id}")))
                            .test_support()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Double-click the layer to add pins · drag to move · right-click deletes"),
                    );
                    for decl in effect.declarations() {
                        effect_box = effect_box.child(crate::widgets::widget_for_decl(
                            crate::widgets::WidgetForDeclArgs {
                                state: state,
                                panel: panel_entity,
                                layer_id: &layer.id,
                                eff_id: &eff_id,
                                decl: &decl,
                                wheels: wheels,
                                enums: enums,
                                cx: cx,
                            },
                        ));
                    }
                }
                // Modular stock plug-ins render from the same declarations
                // as every other effect (scalars + color slots).
                // Color Balance gets a range picker (Shadows / Midtones /
                // Highlights) that filters its nine sliders to one group.
                EffectType::Stock { plugin, .. }
                    if *plugin == project::StockPlugin::ColorBalance =>
                {
                    let range = balance_cats
                        .get(&eff_id)
                        .and_then(|cb| cb.read(cx).selected_value())
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "Shadows".to_string());
                    let prefix = match range.as_str() {
                        "Midtones" => "midtones_",
                        "Highlights" => "highlights_",
                        _ => "shadows_",
                    };
                    let picker: AnyElement = match balance_cats.get(&eff_id) {
                        Some(cb) => div()
                            .id(SharedString::from(format!("stock_balance_cat_{eff_id}")))
                            .test_support()
                            .w(px(140.))
                            .child(Combobox::new(cb).menu_width(px(260.)).into_any_element())
                            .into_any_element(),
                        None => div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(range.clone())
                            .into_any_element(),
                    };
                    effect_box = effect_box.child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .child(div().text_color(cx.theme().muted_foreground).child("Range"))
                            .child(picker),
                    );
                    for decl in effect.declarations() {
                        if decl.field.starts_with(prefix) {
                            effect_box = effect_box.child(crate::widgets::widget_for_decl(
                                crate::widgets::WidgetForDeclArgs {
                                    state: state,
                                    panel: panel_entity,
                                    layer_id: &layer.id,
                                    eff_id: &eff_id,
                                    decl: &decl,
                                    wheels: wheels,
                                    enums: enums,
                                    cx: cx,
                                },
                            ));
                        }
                    }
                }
                EffectType::Stock { .. } => {
                    for decl in effect.declarations() {
                        effect_box = effect_box.child(crate::widgets::widget_for_decl(
                            crate::widgets::WidgetForDeclArgs {
                                state: state,
                                panel: panel_entity,
                                layer_id: &layer.id,
                                eff_id: &eff_id,
                                decl: &decl,
                                wheels: wheels,
                                enums: enums,
                                cx: cx,
                            },
                        ));
                    }
                }
                EffectType::NodeGraph { .. } => {
                    // No params: one Edit Graph button opens the graph window
                    // (graph carried inline on the effect under `graph:{id}`).
                    let st = state.clone();
                    let lid = layer.id.clone();
                    let eid = eff_id.clone();
                    effect_box = effect_box.child(
                        div()
                            .id(SharedString::from(format!("effect_edit_graph_{eff_id}")))
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                            .hover(|h| h.opacity(0.85))
                            .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                crate::modifier_graph_view::open_modifier_graph_window(
                                    st.clone(),
                                    lid.clone(),
                                    format!("graph:{eid}"),
                                    window,
                                    cx,
                                );
                            })
                            .child("Edit Graph"),
                    );
                }
            }

            // AE-style nested collapsible: the header (disclosure, eye,
            // name, trash) always mounts so the card keeps its test id and
            // actions; the parameter body mounts only while expanded.
            let params_body = if fx_open {
                effect_box.into_any_element()
            } else {
                div().into_any_element()
            };
            fx_col = fx_col.child(
                v_flex()
                    .id(SharedString::from(format!("applied_effect_{}", effect.id)))
                    .test_support()
                    .p_2()
                    .rounded_sm()
                    .bg(cx.theme().secondary)
                    .gap_1p5()
                    .border_t_2()
                    .border_color({
                        let show = fx_hover == &Some(row_idx)
                            && fx_drag
                                .as_ref()
                                .map(|(id, _)| id != &effect.id)
                                .unwrap_or(false);
                        if show {
                            ae::fog()
                        } else {
                            cx.theme().secondary.into()
                        }
                    })
                    .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                        let start_y = event.position.y / px(1.0);
                        // Arm a potential reorder drag (commits on mouseup
                        // over another card; plain clicks just interact).
                        p_drag.update(cx, |this, cx| {
                            this.fx_drag = Some((eff_id_drag.clone(), row_idx));
                            this.fx_hover = None;
                            this.fx_start_y = start_y;
                            cx.notify();
                        });
                    })
                    .on_mouse_move(move |event, _window, cx| {
                        // Another card hovered mid-drag → drop target.
                        let y = event.position.y / px(1.0);
                        p_hover.update(cx, |this, cx| {
                            if let Some((_, from)) = this.fx_drag.clone() {
                                if (y - this.fx_start_y).abs() > 4.0
                                    && from != row_idx
                                    && this.fx_hover != Some(row_idx)
                                {
                                    this.fx_hover = Some(row_idx);
                                    cx.notify();
                                }
                            }
                        });
                    })
                    .child(
                        Collapsible::new()
                            .open(fx_open)
                            .child(header_row)
                            .content(params_body),
                    ),
            );
        }
        // Commit/clear on the list (not per card): leaving one card for
        // another must not clear mid-drag; release outside clears.
        let lid_drop = layer.id.clone();
        let s_list_drop = state.clone();
        let p_list_drop = panel_entity.clone();
        let p_list_out = panel_entity.clone();
        fx_col = fx_col
            .on_mouse_up(MouseButton::Left, move |_event, _window, cx| {
                let drag = p_list_drop.read(cx).fx_drag.clone();
                let hover = p_list_drop.read(cx).fx_hover;
                if let (Some((drag_id, _)), Some(target)) = (drag, hover) {
                    let lid = lid_drop.clone();
                    s_list_drop.update(cx, |s, cx| {
                        let _ = s.move_effect_to(&lid, &drag_id, target);
                        cx.notify();
                    });
                }
                p_list_drop.update(cx, |this, cx| {
                    this.fx_drag = None;
                    this.fx_hover = None;
                    cx.notify();
                });
            })
            .on_mouse_up_out(MouseButton::Left, move |_event, _window, cx| {
                p_list_out.update(cx, |this, cx| {
                    this.fx_drag = None;
                    this.fx_hover = None;
                    cx.notify();
                });
            });
        fx_col.into_any_element()
    }
}

impl EventEmitter<PanelEvent> for PropertiesPanel {}

impl Focusable for PropertiesPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PropertiesPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor_for_inputs = self.state.clone();
        let text_inputs =
            window.use_keyed_state("properties_text_inspector_inputs", cx, move |window, cx| {
                let text = cx.new(|cx| InputState::new(window, cx));
                let font_family = cx.new(|cx| InputState::new(window, cx));
                let font_size = cx.new(|cx| InputState::new(window, cx));
                let mut subscriptions = Vec::new();
                for (input, field) in [
                    (text.clone(), "text"),
                    (font_family.clone(), "font"),
                    (font_size.clone(), "size"),
                ] {
                    let editor = editor_for_inputs.clone();
                    subscriptions.push(cx.subscribe(
                        &input,
                        move |_, input, event: &InputEvent, cx| {
                            if !matches!(event, InputEvent::Change) {
                                return;
                            }
                            let value = input.read(cx).value();
                            editor.update(cx, |state, cx| {
                                let Some(layer_id) = state.selected_layer_id.clone() else {
                                    return;
                                };
                                let result = match field {
                                    "text" => state.set_layer_text(&layer_id, &value),
                                    "font" => state.set_layer_font_family(&layer_id, &value),
                                    "size" => value
                                        .parse::<f32>()
                                        .map_err(|_| "Font size must be a number".to_string())
                                        .and_then(|size| {
                                            state.set_layer_font_size(&layer_id, size)
                                        }),
                                    _ => Ok(()),
                                };
                                if result.is_ok() {
                                    cx.notify();
                                }
                            });
                        },
                    ));
                }
                TextInspectorInputs {
                    text,
                    font_family,
                    font_size,
                    _subscriptions: subscriptions,
                }
            });
        let editor_for_fills = self.state.clone();
        // One color editor per fill usage (solid / text fill / text stroke /
        // shape fill): each owns its tab, inputs, drag bounds, and ORIG
        // snapshot, so concurrent sections never share field text.
        let fill_editor = |window: &mut Window, cx: &mut App, key: &'static str| {
            let editor = editor_for_fills.clone();
            let k = key.to_string();
            window.use_keyed_state(format!("fill_color_editor_{key}"), cx, move |window, cx| {
                let editor = editor.clone();
                InspectorColorPicker::new(window, cx, Some(editor.clone()), move |color, cx| {
                    let k = k.clone();
                    editor.update(cx, |state, cx| {
                        let Some(layer_id) = state.selected_layer_id.clone() else {
                            return;
                        };
                        let _ = match k.as_str() {
                            "text_fill" => state.set_layer_text_color(&layer_id, color),
                            "text_stroke" => state.set_layer_stroke_color(&layer_id, color),
                            "shape_fill" => state.set_layer_shape_fill(&layer_id, color),
                            "shape_stroke" => state.set_layer_shape_stroke(&layer_id, color),
                            _ => state.set_layer_solid_color(&layer_id, color),
                        };
                        cx.notify();
                    });
                })
            })
        };
        let solid_color_editor = fill_editor(window, cx, "solid_color");
        let text_fill_editor = fill_editor(window, cx, "text_fill");
        let text_stroke_editor = fill_editor(window, cx, "text_stroke");
        let shape_fill_editor = fill_editor(window, cx, "shape_fill");
        let shape_stroke_editor = fill_editor(window, cx, "shape_stroke");

        // Gradient stop editor: drives the selected stop of the open fill
        // picker (same routing the shared wheel used to do).
        let editor_for_grad = self.state.clone();
        let panel_for_grad = cx.entity().clone();
        let grad_stop_editor =
            window.use_keyed_state("grad_stop_color_editor", cx, move |window, cx| {
                let editor = editor_for_grad.clone();
                let panel_ent = panel_for_grad.clone();
                InspectorColorPicker::new(window, cx, Some(editor.clone()), move |color, cx| {
                    let grad_target: Option<(String, usize)> = (|| {
                        let p = panel_ent.read(cx);
                        let key = p.active_color_picker.clone()?;
                        if p.color_picker_mode.get(&key).map(|s| s.as_str()) != Some("gradient") {
                            None
                        } else {
                            Some((
                                key.clone(),
                                p.color_picker_gradient_stop.get(&key).copied().unwrap_or(0),
                            ))
                        }
                    })();
                    editor.update(cx, |state, cx| {
                        let Some(layer_id) = state.selected_layer_id.clone() else {
                            return;
                        };
                        if let Some((gkey, gsel)) = grad_target {
                            let _ =
                                state.set_fill_gradient_stop_color(&layer_id, &gkey, gsel, color);
                        }
                        cx.notify();
                    });
                })
            });

        let editor_for_chroma = self.state.clone();
        let chroma_color_picker =
            window.use_keyed_state("properties_chroma_color_picker", cx, move |window, cx| {
                let editor = editor_for_chroma.clone();
                InspectorColorPicker::new(window, cx, Some(editor.clone()), move |color, cx| {
                    editor.update(cx, |state, cx| {
                        let eff_id = state.selected_layer().and_then(|layer| {
                            layer
                                .effects
                                .iter()
                                .find(|e| matches!(e.effect_type, EffectType::ChromaKey { .. }))
                                .map(|e| e.id.clone())
                        });
                        if let Some(id) = eff_id {
                            let _ = state.set_chroma_key_color(&id, color);
                            cx.notify();
                        }
                    });
                })
            });

        let editor_for_tb = self.state.clone();
        let tint_black_color_picker = window.use_keyed_state(
            "properties_tint_black_color_picker",
            cx,
            move |window, cx| {
                let editor = editor_for_tb.clone();
                InspectorColorPicker::new(window, cx, Some(editor.clone()), move |color, cx| {
                    editor.update(cx, |state, cx| {
                        let eff_id = state.selected_layer().and_then(|layer| {
                            layer
                                .effects
                                .iter()
                                .find(|e| matches!(e.effect_type, EffectType::Tint { .. }))
                                .map(|e| e.id.clone())
                        });
                        if let Some(id) = eff_id {
                            let _ = state.set_tint_colors(&id, Some(color), None);
                            cx.notify();
                        }
                    });
                })
            },
        );

        let editor_for_tw = self.state.clone();
        let tint_white_color_picker = window.use_keyed_state(
            "properties_tint_white_color_picker",
            cx,
            move |window, cx| {
                let editor = editor_for_tw.clone();
                InspectorColorPicker::new(window, cx, Some(editor.clone()), move |color, cx| {
                    editor.update(cx, |state, cx| {
                        let eff_id = state.selected_layer().and_then(|layer| {
                            layer
                                .effects
                                .iter()
                                .find(|e| matches!(e.effect_type, EffectType::Tint { .. }))
                                .map(|e| e.id.clone())
                        });
                        if let Some(id) = eff_id {
                            let _ = state.set_tint_colors(&id, None, Some(color));
                            cx.notify();
                        }
                    });
                })
            },
        );

        let editor_for_shadow = self.state.clone();
        let shadow_color_picker =
            window.use_keyed_state("properties_shadow_color_picker", cx, move |window, cx| {
                let editor = editor_for_shadow.clone();
                InspectorColorPicker::new(window, cx, Some(editor.clone()), move |color, cx| {
                    editor.update(cx, |state, cx| {
                        let eff_id = state.selected_layer().and_then(|layer| {
                            layer
                                .effects
                                .iter()
                                .find(|e| matches!(e.effect_type, EffectType::DropShadow { .. }))
                                .map(|e| e.id.clone())
                        });
                        if let Some(id) = eff_id {
                            let _ = state.set_drop_shadow_color(&id, color);
                            cx.notify();
                        }
                    });
                })
            });

        // Sync text inputs with current selected layer before reading state
        // (effect colors flow straight into the inline editors each render).
        let layer_info = {
            let state = self.state.read(cx);
            state
                .selected_layer()
                .map(|l| (l.id.clone(), l.source.clone()))
        };

        // Sync the single Shader Lab source editor slot. The key embeds the
        // opened effect id + source hash so Apply/presets/imports refresh the
        // draft while typing never loses it.
        {
            let (open_id, open_src) = {
                let st = self.state.read(cx);
                let open = self.shader_editor_open.clone();
                let src = open.as_ref().and_then(|id| {
                    st.selected_layer()
                        .and_then(|l| l.get_effect(id))
                        .and_then(|e| e.shader_source().map(str::to_string))
                });
                (open, src)
            };
            let want_key: Option<(String, u64)> = open_id
                .zip(open_src.clone())
                .map(|(id, src)| (id, renderer::shader_lab::hash_source(&src)));
            if self.shader_editor_key != want_key {
                self.shader_editor_key = want_key;
                self.shader_editor = open_src.map(|src| {
                    cx.new(|cx| {
                        let mut st = TextareaState::new(window, cx);
                        st.set_value(src, window, cx);
                        st
                    })
                });
            }
        }

        if let Some((
            _,
            LayerSource::Text {
                text,
                font_family,
                font_size,
                ..
            },
        )) = layer_info.as_ref()
        {
            let text_in = text_inputs.read(cx).text.clone();
            let font_in = text_inputs.read(cx).font_family.clone();
            let size_in = text_inputs.read(cx).font_size.clone();

            let target_text = text.value.clone();
            let target_font = font_family.clone();
            let target_size = format!("{:.0}", font_size.value);

            text_in.update(cx, |inp, cx| {
                if inp.value() != target_text.as_str() {
                    inp.set_value(target_text.as_str(), window, cx);
                }
            });
            font_in.update(cx, |inp, cx| {
                if inp.value() != target_font.as_str() {
                    inp.set_value(target_font.as_str(), window, cx);
                }
            });
            size_in.update(cx, |inp, cx| {
                if inp.value() != target_size.as_str() {
                    inp.set_value(target_size.as_str(), window, cx);
                }
            });
        }

        // Dynamic color wheels, one per effect color field on the selected
        // layer. Created here (before the state read-guard) with the same
        // keyed pattern as the fixed chroma/tint/shadow pickers above, so
        // every color param gets a real wheel, not just presets.
        let fx_color_targets: Vec<(String, &'static str)> = {
            let s = self.state.read(cx);
            match s
                .active_composition()
                .zip(s.selected_layer_id.clone())
                .and_then(|(c, lid)| c.get_layer(&lid))
            {
                Some(layer) => layer
                    .effects
                    .iter()
                    .flat_map(|e| {
                        fx_color_fields(e)
                            .into_iter()
                            .map(move |f| (e.id.clone(), f))
                    })
                    .collect(),
                None => Vec::new(),
            }
        };
        let fx_editor = self.state.clone();
        // Null-layer gizmo tint editor: one picker for the selected null,
        // keyed by layer id so undo resyncs by construction.
        let null_wheel_target = {
            let s = self.state.read(cx);
            s.active_composition()
                .zip(s.selected_layer_id.clone())
                .and_then(|(c, lid)| c.get_layer(&lid))
                .filter(|l| matches!(l.source, LayerSource::Null { .. }))
                .map(|l| l.id.clone())
        };
        let null_gizmo_wheel = null_wheel_target.map(|lid| {
            let st = self.state.clone();
            let lid_w = lid.clone();
            window.use_keyed_state(
                SharedString::from(format!("null_gizmo_wheel_{lid}")),
                cx,
                move |window, cx| {
                    let st = st.clone();
                    let lid = lid_w.clone();
                    InspectorColorPicker::new(window, cx, Some(st.clone()), move |color, cx| {
                        st.update(cx, |s, cx| {
                            let _ = s.set_null_gizmo_color(&lid, color);
                            cx.notify();
                        });
                    })
                },
            )
        });
        let mut fx_wheels: HashMap<(String, String), Entity<InspectorColorPicker>> = HashMap::new();
        for (eid, field) in fx_color_targets {
            let editor = fx_editor.clone();
            let eid_w = eid.clone();
            let field_w = field.to_string();
            let picker = window.use_keyed_state(
                SharedString::from(format!("fx_wheel_{eid}_{field}")),
                cx,
                move |window, cx| {
                    let editor = editor.clone();
                    InspectorColorPicker::new(window, cx, Some(editor.clone()), move |color, cx| {
                        let eid_c = eid_w.clone();
                        let field_c = field_w.clone();
                        editor.update(cx, |state, cx| {
                            if let Some(lid) = state.selected_layer_id.clone() {
                                let present = state
                                    .active_composition()
                                    .and_then(|c| c.get_layer(&lid))
                                    .and_then(|l| l.get_effect(&eid_c))
                                    .is_some();
                                if present {
                                    let _ = state.set_effect_color(&lid, &eid_c, &field_c, color);
                                    cx.notify();
                                }
                            }
                        });
                    })
                },
            );
            fx_wheels.insert((eid, field.to_string()), picker);
        }

        // Enum Select states, one per ShaderLab enum param on the selected
        // layer (kit Select: keyboard nav, search, dismissal and a11y come
        // free). Keyed by (effect, param, index) so external changes (undo)
        // resync by construction; Confirm commits through the shader
        // setter. States + subscriptions live on the panel — never rebuilt
        // in render — with stale keys pruned every frame.
        let fx_enum_targets: Vec<(String, String, Vec<String>, usize)> = {
            let s = self.state.read(cx);
            match s
                .active_composition()
                .zip(s.selected_layer_id.clone())
                .and_then(|(c, lid)| c.get_layer(&lid))
            {
                Some(layer) => layer
                    .effects
                    .iter()
                    .flat_map(|e| {
                        let eid = e.id.clone();
                        match &e.effect_type {
                            EffectType::ShaderLab { params, values, .. } => params
                                .iter()
                                .filter_map(|p| {
                                    let project::shader::ShaderParamType::Enum { options } =
                                        &p.param_type
                                    else {
                                        return None;
                                    };
                                    let idx = match values.get(&p.name) {
                                        Some(project::ShaderParamValue::Int(v)) => (*v)
                                            .clamp(0, options.len().saturating_sub(1) as i32)
                                            as usize,
                                        _ => 0,
                                    };
                                    Some((eid.clone(), p.name.clone(), options.clone(), idx))
                                })
                                .collect::<Vec<_>>(),
                            _ => Vec::new(),
                        }
                    })
                    .collect(),
                None => Vec::new(),
            }
        };
        // Effect-declaration enums (Tiler layout/cell shape): same retained
        // pattern, committed through the generic enum setter. Keys are
        // prefixed (`fx:`) so they never collide with shader-param keys.
        let fx_decl_enum_targets: Vec<(String, String, Vec<String>, usize)> = {
            let s = self.state.read(cx);
            match s
                .active_composition()
                .zip(s.selected_layer_id.clone())
                .and_then(|(c, lid)| c.get_layer(&lid))
            {
                Some(layer) => layer
                    .effects
                    .iter()
                    .flat_map(|e| {
                        let eid = e.id.clone();
                        e.declarations()
                            .into_iter()
                            .filter_map(|d| {
                                if d.widget != project::WidgetKind::Dropdown {
                                    return None;
                                }
                                let project::PropValue::EnumSel { index } = d.value else {
                                    return None;
                                };
                                if d.meta.options.is_empty() {
                                    return None;
                                }
                                let idx = index.min(d.meta.options.len() - 1);
                                Some((eid.clone(), d.field.clone(), d.meta.options.clone(), idx))
                            })
                            .collect::<Vec<_>>()
                    })
                    .collect(),
                None => Vec::new(),
            }
        };
        let mut fx_selects: HashMap<
            (String, String),
            Entity<ComboboxState<SearchableVec<String>>>,
        > = HashMap::new();
        let mut fx_enums: HashMap<(String, String), Entity<ComboboxState<SearchableVec<String>>>> =
            HashMap::new();
        // Color Balance range picker (Shadows / Midtones / Highlights):
        // display-only selection read back at render time to filter the
        // nine sliders, so no commit subscription is needed.
        let mut stock_bal_cats: HashMap<String, Entity<ComboboxState<SearchableVec<String>>>> =
            HashMap::new();
        {
            let live: HashSet<(String, String, usize)> = fx_enum_targets
                .iter()
                .map(|(e, p, _, i)| (e.clone(), p.clone(), *i))
                .collect();
            let enum_live: HashSet<(String, String, usize)> = fx_decl_enum_targets
                .iter()
                .map(|(e, p, _, i)| (format!("fx:{e}"), p.clone(), *i))
                .collect();
            let bal_live: HashSet<(String, String, usize)> = {
                let s = self.state.read(cx);
                s.active_composition()
                    .zip(s.selected_layer_id.clone())
                    .and_then(|(c, lid)| c.get_layer(&lid))
                    .map(|l| {
                        l.effects
                            .iter()
                            .filter(|e| {
                                matches!(
                                    &e.effect_type,
                                    EffectType::Stock { plugin, .. }
                                    if *plugin == project::StockPlugin::ColorBalance
                                )
                            })
                            .map(|e| (e.id.clone(), "range".to_string(), 0usize))
                            .collect::<HashSet<_>>()
                    })
                    .unwrap_or_default()
            };
            self.combo_states
                .retain(|k, _| live.contains(k) || enum_live.contains(k) || bal_live.contains(k));
            self.combo_subs
                .retain(|k, _| live.contains(k) || enum_live.contains(k) || bal_live.contains(k));
            for (eid, pname, options, idx) in &fx_enum_targets {
                let key = (eid.clone(), pname.clone(), *idx);
                if !self.combo_states.contains_key(&key) {
                    let delegate = SearchableVec::new(options.clone());
                    let st = cx.new(|cx| {
                        ComboboxState::new(delegate, vec![IndexPath::new(*idx)], window, cx)
                    });
                    let editor = self.state.clone();
                    let (eid_s, pname_s, opts_s) = (eid.clone(), pname.clone(), options.clone());
                    let sub = cx.subscribe(
                        &st,
                        move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                            let vals = match event {
                                ComboboxEvent::Confirm(v) => v,
                                ComboboxEvent::Change(v) => v,
                            };
                            let Some(v) = vals.first() else {
                                return;
                            };
                            let i = opts_s.iter().position(|o| o == v).unwrap_or(0) as f32;
                            editor.update(cx, |state, cx| {
                                let _ = state.set_shaderlab_param(&eid_s, &pname_s, i);
                                cx.notify();
                            });
                        },
                    );
                    self.combo_states.insert(key.clone(), st);
                    self.combo_subs.insert(key, sub);
                }
                if let Some(st) = self.combo_states.get(&(eid.clone(), pname.clone(), *idx)) {
                    fx_selects.insert((eid.clone(), pname.clone()), st.clone());
                }
            }
            for (eid, field, options, idx) in &fx_decl_enum_targets {
                let key = (format!("fx:{eid}"), field.clone(), *idx);
                if !self.combo_states.contains_key(&key) {
                    let delegate = SearchableVec::new(options.clone());
                    let st = cx.new(|cx| {
                        ComboboxState::new(delegate, vec![IndexPath::new(*idx)], window, cx)
                    });
                    let editor = self.state.clone();
                    let (eid_s, field_s, opts_s) = (eid.clone(), field.clone(), options.clone());
                    let sub = cx.subscribe(
                        &st,
                        move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                            let vals = match event {
                                ComboboxEvent::Confirm(v) => v,
                                ComboboxEvent::Change(v) => v,
                            };
                            let Some(v) = vals.first() else {
                                return;
                            };
                            let i = opts_s.iter().position(|o| o == v).unwrap_or(0);
                            editor.update(cx, |state, cx| {
                                if let Some(lid) = state.selected_layer_id.clone() {
                                    let _ = state.set_effect_enum(&lid, &eid_s, &field_s, i);
                                    cx.notify();
                                }
                            });
                        },
                    );
                    self.combo_states.insert(key.clone(), st);
                    self.combo_subs.insert(key, sub);
                }
                if let Some(st) = self
                    .combo_states
                    .get(&(format!("fx:{eid}"), field.clone(), *idx))
                {
                    fx_enums.insert((eid.clone(), field.clone()), st.clone());
                }
            }
            for (eid, _, _) in &bal_live {
                let key = (eid.clone(), "range".to_string(), 0usize);
                if !self.combo_states.contains_key(&key) {
                    let delegate = SearchableVec::new(vec![
                        "Shadows".to_string(),
                        "Midtones".to_string(),
                        "Highlights".to_string(),
                    ]);
                    let st = cx.new(|cx| {
                        ComboboxState::new(delegate, vec![IndexPath::new(0)], window, cx)
                    });
                    self.combo_states.insert(key.clone(), st);
                }
                if let Some(st) = self.combo_states.get(&key) {
                    stock_bal_cats.insert(eid.clone(), st.clone());
                }
            }
        }

        // Retain and sync Combobox states for Font Family, Font Style, Blend Mode, Track Matte, Parent Layer
        {
            let selected_info = {
                let st = self.state.read(cx);
                st.selected_layer().map(|l| {
                    (
                        l.id.clone(),
                        l.blend_mode,
                        l.matte_mode,
                        l.parent_id.clone(),
                        match &l.source {
                            LayerSource::Text {
                                font_family,
                                weight,
                                align,
                                stroke_position,
                                paint_order,
                                vertical_align,
                                ..
                            } => Some((
                                font_family.clone(),
                                *weight,
                                *align,
                                stroke_position.clone(),
                                paint_order.clone(),
                                vertical_align.clone(),
                            )),
                            _ => None,
                        },
                    )
                })
            };

            if let Some((sel_lid, cur_bm, cur_matte, cur_parent, text_info)) = selected_info {
                if let Some((
                    cur_fam,
                    cur_w,
                    cur_align,
                    cur_stroke_pos,
                    cur_paint_order,
                    cur_vert_align,
                )) = text_info
                {
                    let font_key = format!("text_font_family_{sel_lid}");
                    if !self.combobox_states.contains_key(&font_key) {
                        let sys_fonts = EditorState::available_system_fonts().to_vec();
                        let sel_idx = sys_fonts.iter().position(|f| f == &cur_fam).unwrap_or(0);
                        let delegate = SearchableVec::new(sys_fonts);
                        let cb = cx.new(|cx| {
                            ComboboxState::new(delegate, vec![IndexPath::new(sel_idx)], window, cx)
                                .searchable(true)
                        });
                        let s_f = self.state.clone();
                        let lid_c = sel_lid.clone();
                        let sub = cx.subscribe(
                            &cb,
                            move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                                let vals = match event {
                                    ComboboxEvent::Confirm(v) => v,
                                    ComboboxEvent::Change(v) => v,
                                };
                                if let Some(font_name) = vals.first() {
                                    s_f.update(cx, |s, cx| {
                                        let _ = s.set_layer_font_family(&lid_c, font_name);
                                        cx.notify();
                                    });
                                }
                            },
                        );
                        self.combobox_states.insert(font_key.clone(), cb.clone());
                        self.combobox_subs.insert(font_key, sub);
                        self.combobox_states
                            .insert("text_font_family".to_string(), cb);
                    }

                    let style_key = format!("text_font_style_{sel_lid}");
                    if !self.combobox_states.contains_key(&style_key) {
                        let style_options = vec![
                            "Regular".to_string(),
                            "Medium".to_string(),
                            "SemiBold".to_string(),
                            "Bold".to_string(),
                            "Black".to_string(),
                        ];
                        let sel_style_idx = font_style_index(cur_w);
                        let delegate = SearchableVec::new(style_options);
                        let cb = cx.new(|cx| {
                            ComboboxState::new(
                                delegate,
                                vec![IndexPath::new(sel_style_idx)],
                                window,
                                cx,
                            )
                        });
                        let s_w = self.state.clone();
                        let lid_c = sel_lid.clone();
                        let sub = cx.subscribe(
                            &cb,
                            move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                                let vals = match event {
                                    ComboboxEvent::Confirm(v) => v,
                                    ComboboxEvent::Change(v) => v,
                                };
                                if let Some(style_name) = vals.first() {
                                    let w = font_weight_from_label(style_name);
                                    s_w.update(cx, |s, cx| {
                                        let _ = s.set_layer_font_weight(&lid_c, w);
                                        cx.notify();
                                    });
                                }
                            },
                        );
                        self.combobox_states.insert(style_key.clone(), cb.clone());
                        self.combobox_subs.insert(style_key, sub);
                        self.combobox_states
                            .insert("text_font_style".to_string(), cb);
                    }

                    // Stroke Position Combobox (Center / Inside / Outside)
                    let sp_key = format!("text_stroke_pos_{sel_lid}");
                    if !self.combobox_states.contains_key(&sp_key) {
                        let sp_options = ["Center", "Inside", "Outside"]
                            .into_iter()
                            .map(str::to_string)
                            .collect::<Vec<_>>();
                        let sel_sp_idx = sp_options
                            .iter()
                            .position(|o| o.eq_ignore_ascii_case(&cur_stroke_pos))
                            .unwrap_or(0);
                        let delegate = SearchableVec::new(sp_options);
                        let cb = cx.new(|cx| {
                            ComboboxState::new(
                                delegate,
                                vec![IndexPath::new(sel_sp_idx)],
                                window,
                                cx,
                            )
                        });
                        let s_sp = self.state.clone();
                        let lid_c = sel_lid.clone();
                        let sub = cx.subscribe(
                            &cb,
                            move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                                let vals = match event {
                                    ComboboxEvent::Confirm(v) => v,
                                    ComboboxEvent::Change(v) => v,
                                };
                                if let Some(name) = vals.first() {
                                    s_sp.update(cx, |s, cx| {
                                        let _ = s.set_layer_stroke_position(&lid_c, name.as_str());
                                        cx.notify();
                                    });
                                }
                            },
                        );
                        self.combobox_states.insert(sp_key.clone(), cb.clone());
                        self.combobox_subs.insert(sp_key, sub);
                        self.combobox_states
                            .insert("text_stroke_pos".to_string(), cb);
                    }

                    // Paint Order Combobox
                    let po_key = format!("text_paint_order_{sel_lid}");
                    if !self.combobox_states.contains_key(&po_key) {
                        let po_options = ["Fill over Stroke", "Stroke over Fill"]
                            .into_iter()
                            .map(str::to_string)
                            .collect::<Vec<_>>();
                        let sel_po_idx = po_options
                            .iter()
                            .position(|o| o.eq_ignore_ascii_case(&cur_paint_order))
                            .unwrap_or(0);
                        let delegate = SearchableVec::new(po_options);
                        let cb = cx.new(|cx| {
                            ComboboxState::new(
                                delegate,
                                vec![IndexPath::new(sel_po_idx)],
                                window,
                                cx,
                            )
                        });
                        let s_po = self.state.clone();
                        let lid_c = sel_lid.clone();
                        let sub = cx.subscribe(
                            &cb,
                            move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                                let vals = match event {
                                    ComboboxEvent::Confirm(v) => v,
                                    ComboboxEvent::Change(v) => v,
                                };
                                if let Some(name) = vals.first() {
                                    s_po.update(cx, |s, cx| {
                                        let _ = s.set_layer_paint_order(&lid_c, name.as_str());
                                        cx.notify();
                                    });
                                }
                            },
                        );
                        self.combobox_states.insert(po_key.clone(), cb.clone());
                        self.combobox_subs.insert(po_key, sub);
                        self.combobox_states
                            .insert("text_paint_order".to_string(), cb);
                    }

                    // Horizontal Alignment Combobox
                    let ta_key = format!("text_align_{sel_lid}");
                    if !self.combobox_states.contains_key(&ta_key) {
                        let delegate = SearchableVec::new(
                            project::TextAlign::ALL
                                .iter()
                                .map(|a| a.label().to_string())
                                .collect::<Vec<_>>(),
                        );
                        let cb = cx.new(|cx| {
                            ComboboxState::new(
                                delegate,
                                vec![IndexPath::new(cur_align.index())],
                                window,
                                cx,
                            )
                        });
                        let s_a = self.state.clone();
                        let lid_c = sel_lid.clone();
                        let sub = cx.subscribe(
                            &cb,
                            move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                                let vals = match event {
                                    ComboboxEvent::Confirm(v) => v,
                                    ComboboxEvent::Change(v) => v,
                                };
                                if let Some(name) = vals.first() {
                                    if let Some(align) = project::TextAlign::from_label(name) {
                                        s_a.update(cx, |s, cx| {
                                            let _ = s.set_layer_text_align(&lid_c, align);
                                            cx.notify();
                                        });
                                    }
                                }
                            },
                        );
                        self.combobox_states.insert(ta_key.clone(), cb.clone());
                        self.combobox_subs.insert(ta_key, sub);
                        self.combobox_states.insert("text_align".to_string(), cb);
                    }

                    // Vertical Alignment Combobox (model stores lowercase codes)
                    let va_key = format!("text_vert_{sel_lid}");
                    if !self.combobox_states.contains_key(&va_key) {
                        let va_options = ["Top", "Center", "Bottom"]
                            .into_iter()
                            .map(str::to_string)
                            .collect::<Vec<_>>();
                        let sel_va_idx = va_options
                            .iter()
                            .position(|o| o.eq_ignore_ascii_case(&cur_vert_align))
                            .unwrap_or(0);
                        let delegate = SearchableVec::new(va_options);
                        let cb = cx.new(|cx| {
                            ComboboxState::new(
                                delegate,
                                vec![IndexPath::new(sel_va_idx)],
                                window,
                                cx,
                            )
                        });
                        let s_v = self.state.clone();
                        let lid_c = sel_lid.clone();
                        let sub = cx.subscribe(
                            &cb,
                            move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                                let vals = match event {
                                    ComboboxEvent::Confirm(v) => v,
                                    ComboboxEvent::Change(v) => v,
                                };
                                if let Some(name) = vals.first() {
                                    let code = name.to_lowercase();
                                    s_v.update(cx, |s, cx| {
                                        let _ = s.set_layer_vertical_align(&lid_c, code.as_str());
                                        cx.notify();
                                    });
                                }
                            },
                        );
                        self.combobox_states.insert(va_key.clone(), cb.clone());
                        self.combobox_subs.insert(va_key, sub);
                        self.combobox_states.insert("text_vert".to_string(), cb);
                    }
                }

                // Blend Mode Combobox
                let bm_key = format!("props_blend_mode_{sel_lid}");
                if !self.combobox_states.contains_key(&bm_key) {
                    let bm_options: Vec<String> = project::BlendMode::ALL
                        .iter()
                        .map(|b| b.as_str().to_string())
                        .collect();
                    let sel_bm_idx = project::BlendMode::ALL
                        .iter()
                        .position(|b| b == &cur_bm)
                        .unwrap_or(0);
                    let delegate = SearchableVec::new(bm_options);
                    let cb = cx.new(|cx| {
                        ComboboxState::new(delegate, vec![IndexPath::new(sel_bm_idx)], window, cx)
                    });
                    let s_b = self.state.clone();
                    let lid_c = sel_lid.clone();
                    let sub = cx.subscribe(
                        &cb,
                        move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                            let vals = match event {
                                ComboboxEvent::Confirm(v) => v,
                                ComboboxEvent::Change(v) => v,
                            };
                            if let Some(name) = vals.first() {
                                apply_blend_mode_option(&s_b, &lid_c, name, cx);
                            }
                        },
                    );
                    self.combobox_states.insert(bm_key.clone(), cb.clone());
                    self.combobox_subs.insert(bm_key, sub);
                    self.combobox_states
                        .insert("props_blend_mode".to_string(), cb);
                }

                // Track Matte Combobox
                let tm_key = format!("props_track_matte_{sel_lid}");
                if !self.combobox_states.contains_key(&tm_key) {
                    let tm_options = vec![
                        "No Matte".to_string(),
                        "Alpha Matte".to_string(),
                        "Alpha Invert".to_string(),
                        "Luma Matte".to_string(),
                        "Luma Invert".to_string(),
                    ];
                    let sel_tm_idx = match cur_matte {
                        project::TrackMatteMode::None => 0,
                        project::TrackMatteMode::Alpha => 1,
                        project::TrackMatteMode::AlphaInverted => 2,
                        project::TrackMatteMode::Luma => 3,
                        project::TrackMatteMode::LumaInverted => 4,
                    };
                    let delegate = SearchableVec::new(tm_options);
                    let cb = cx.new(|cx| {
                        ComboboxState::new(delegate, vec![IndexPath::new(sel_tm_idx)], window, cx)
                    });
                    let s_m = self.state.clone();
                    let lid_c = sel_lid.clone();
                    let sub = cx.subscribe(
                        &cb,
                        move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                            let vals = match event {
                                ComboboxEvent::Confirm(v) => v,
                                ComboboxEvent::Change(v) => v,
                            };
                            if let Some(name) = vals.first() {
                                apply_track_matte_option(&s_m, &lid_c, name, cx);
                            }
                        },
                    );
                    self.combobox_states.insert(tm_key.clone(), cb.clone());
                    self.combobox_subs.insert(tm_key, sub);
                    self.combobox_states
                        .insert("props_track_matte".to_string(), cb);
                }

                // Parent Layer Combobox
                let pl_key = format!("props_parent_layer_{sel_lid}");
                // Fingerprint: layer add/remove/rename or reparent drops the
                // state so the ensure below rebuilds it immediately.
                {
                    let cands = parent_candidates(self.state.read(cx), &sel_lid);
                    let mut sel_idx = 0usize;
                    let mut fp = String::from("None (unparent)");
                    for (i, (cid, cname)) in cands.iter().enumerate() {
                        if cur_parent.as_deref() == Some(cid.as_str()) {
                            sel_idx = i + 1;
                        }
                        fp.push('|');
                        fp.push_str(cname);
                        fp.push('|');
                        fp.push_str(cid);
                    }
                    fp = format!("{sel_idx}|{fp}");
                    if self.combobox_fp.get(&pl_key) != Some(&fp) {
                        self.combobox_states.remove(&pl_key);
                        self.combobox_subs.remove(&pl_key);
                        self.combobox_fp.insert(pl_key.clone(), fp);
                    }
                }
                if !self.combobox_states.contains_key(&pl_key) {
                    let candidates: Vec<(String, String)> =
                        parent_candidates(self.state.read(cx), &sel_lid);

                    let mut pl_options = vec!["None (unparent)".to_string()];
                    let mut sel_pl_idx = 0;
                    for (i, (cid, cname)) in candidates.iter().enumerate() {
                        let opt_str = format!("{cname} ({cid})");
                        if cur_parent.as_deref() == Some(cid.as_str()) {
                            sel_pl_idx = i + 1;
                        }
                        pl_options.push(opt_str);
                    }
                    let delegate = SearchableVec::new(pl_options);
                    let cb = cx.new(|cx| {
                        ComboboxState::new(delegate, vec![IndexPath::new(sel_pl_idx)], window, cx)
                    });
                    let s_p = self.state.clone();
                    let lid_c = sel_lid.clone();
                    let cands_c = candidates.clone();
                    let sub = cx.subscribe(
                        &cb,
                        move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                            let vals = match event {
                                ComboboxEvent::Confirm(v) => v,
                                ComboboxEvent::Change(v) => v,
                            };
                            if let Some(opt_name) = vals.first() {
                                apply_parent_option(&s_p, &lid_c, opt_name, &cands_c, cx);
                            }
                        },
                    );
                    self.combobox_states.insert(pl_key.clone(), cb.clone());
                    self.combobox_subs.insert(pl_key.clone(), sub);
                    self.combobox_states
                        .insert("props_parent_layer".to_string(), cb);
                }
                // Mask Mode Comboboxes for this layer's masks.
                let mask_descs: Vec<(String, String, usize)> = self
                    .state
                    .read(cx)
                    .selected_layer()
                    .map(|l| {
                        l.masks
                            .iter()
                            .map(|m| {
                                let idx = project::MaskMode::ALL
                                    .iter()
                                    .position(|x| x == &m.mode)
                                    .unwrap_or(0);
                                (m.id.clone(), m.mode.label().to_string(), idx)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let mut mask_live: HashSet<String> = HashSet::new();
                for (mid, _label, idx) in &mask_descs {
                    let key = format!("mask_mode_{mid}");
                    mask_live.insert(key.clone());
                    if !self.combobox_states.contains_key(&key) {
                        let delegate = SearchableVec::new(
                            project::MaskMode::ALL
                                .iter()
                                .map(|m| m.label().to_string())
                                .collect::<Vec<_>>(),
                        );
                        let cb = cx.new(|cx| {
                            ComboboxState::new(delegate, vec![IndexPath::new(*idx)], window, cx)
                        });
                        let s_m = self.state.clone();
                        let lid_c = sel_lid.clone();
                        let mid_c = mid.clone();
                        let sub = cx.subscribe(
                            &cb,
                            move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                                let vals = match event {
                                    ComboboxEvent::Confirm(v) => v,
                                    ComboboxEvent::Change(v) => v,
                                };
                                if let Some(name) = vals.first() {
                                    if let Some(mode) = project::MaskMode::from_label(name) {
                                        s_m.update(cx, |s, cx| {
                                            let _ = s.set_mask_mode(&lid_c, &mid_c, mode);
                                            cx.notify();
                                        });
                                    }
                                }
                            },
                        );
                        self.combobox_states.insert(key.clone(), cb);
                        self.combobox_subs.insert(key, sub);
                    }
                }
                self.combobox_states
                    .retain(|k, _| !k.starts_with("mask_mode_") || mask_live.contains(k));
                self.combobox_subs
                    .retain(|k, _| !k.starts_with("mask_mode_") || mask_live.contains(k));
                // Re-sync displayed picks that drifted (undo, timeline edits,
                // renames). Font family/style lists are expensive to rebuild,
                // so only the cheap option sets re-sync here.
                {
                    let (parent_label, parent_idx) = {
                        let cands = parent_candidates(self.state.read(cx), &sel_lid);
                        let mut label = "None (unparent)".to_string();
                        let mut idx = 0usize;
                        for (i, (cid, cname)) in cands.iter().enumerate() {
                            if cur_parent.as_deref() == Some(cid.as_str()) {
                                label = format!("{cname} ({cid})");
                                idx = i + 1;
                            }
                        }
                        (label, idx)
                    };
                    let bm_idx = project::BlendMode::ALL
                        .iter()
                        .position(|b| b == &cur_bm)
                        .unwrap_or(0);
                    let text_wants: Vec<(String, usize, String)> = self
                        .state
                        .read(cx)
                        .selected_layer()
                        .and_then(|l| match &l.source {
                            LayerSource::Text {
                                align,
                                stroke_position,
                                paint_order,
                                vertical_align,
                                ..
                            } => {
                                let sp_opts = ["Center", "Inside", "Outside"];
                                let sp_idx = sp_opts
                                    .iter()
                                    .position(|o| o.eq_ignore_ascii_case(stroke_position))
                                    .unwrap_or(0);
                                let po_opts = ["Fill over Stroke", "Stroke over Fill"];
                                let po_idx = po_opts
                                    .iter()
                                    .position(|o| o.eq_ignore_ascii_case(paint_order))
                                    .unwrap_or(0);
                                let va_opts = ["Top", "Center", "Bottom"];
                                let va_idx = va_opts
                                    .iter()
                                    .position(|o| o.eq_ignore_ascii_case(vertical_align))
                                    .unwrap_or(0);
                                Some(vec![
                                    (
                                        format!("text_stroke_pos_{sel_lid}"),
                                        sp_idx,
                                        sp_opts[sp_idx].to_string(),
                                    ),
                                    (
                                        format!("text_paint_order_{sel_lid}"),
                                        po_idx,
                                        po_opts[po_idx].to_string(),
                                    ),
                                    (
                                        format!("text_align_{sel_lid}"),
                                        align.index(),
                                        align.label().to_string(),
                                    ),
                                    (
                                        format!("text_vert_{sel_lid}"),
                                        va_idx,
                                        va_opts[va_idx].to_string(),
                                    ),
                                ])
                            }
                            _ => None,
                        })
                        .unwrap_or_default();
                    let wants: Vec<(String, usize, String)> = mask_descs
                        .iter()
                        .map(|(mid, label, idx)| (format!("mask_mode_{mid}"), *idx, label.clone()))
                        .chain(text_wants)
                        .chain([
                            (
                                format!("props_blend_mode_{sel_lid}"),
                                bm_idx,
                                cur_bm.as_str().to_string(),
                            ),
                            (
                                format!("props_track_matte_{sel_lid}"),
                                track_matte_index(cur_matte),
                                track_matte_label(cur_matte).to_string(),
                            ),
                            (pl_key.clone(), parent_idx, parent_label),
                        ])
                        .collect();
                    for (key, idx, label) in wants {
                        if let Some(cb) = self.combobox_states.get(&key) {
                            sync_combo_selection(cb, idx, &label, window, cx);
                        }
                    }
                }
            } else {
                self.combobox_states.clear();
                self.combobox_subs.clear();
                self.combobox_fp.clear();
            }
        }

        let state = self.state.read(cx);
        let selected_layer = state.selected_layer();

        let (header_title, layer_type_title) = match selected_layer {
            Some(l) => {
                let type_str = match &l.source {
                    LayerSource::Solid { .. } => "Solid Layer",
                    LayerSource::Image { .. } => "Image Layer",
                    LayerSource::Video { .. } => "Video Layer",
                    LayerSource::Text { .. } => "Text Layer",
                    LayerSource::Shape { .. } => "Shape Layer",
                    LayerSource::NestedComposition { .. } => "Pre-comp Layer",
                    LayerSource::Adjustment => "Adjustment Layer",
                    LayerSource::Null { .. } => "Null Layer",
                    _ => "2D Layer",
                };
                let idx = state
                    .active_composition()
                    .and_then(|c| c.layers.iter().position(|x| x.id == l.id))
                    .map(|i| i + 1)
                    .unwrap_or(1);
                (format!("{} (Layer {})", l.name, idx), type_str.to_string())
            }
            None => ("No Layer Selected".to_string(), "-".to_string()),
        };

        let panel_entity = cx.entity();
        let s_up_prop = self.state.clone();
        let s_down_prop = self.state.clone();
        let s_del_prop = self.state.clone();

        let mut header_actions = h_flex().gap_1p5().items_center().child(
            div()
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .bg(cx.theme().muted)
                .text_xs()
                .child(layer_type_title),
        );

        if selected_layer.is_some() {
            header_actions = header_actions
                .child(
                    div()
                        .cursor_pointer()
                        .p_0p5()
                        .rounded_sm()
                        .hover(|s| s.bg(cx.theme().muted))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_up_prop.update(cx, |s, cx| {
                                let _ = s.move_selected_layer_up();
                                cx.notify();
                            });
                        })
                        .child(icon_box(IconName::ChevronUp)),
                )
                .child(
                    div()
                        .cursor_pointer()
                        .p_0p5()
                        .rounded_sm()
                        .hover(|s| s.bg(cx.theme().muted))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_down_prop.update(cx, |s, cx| {
                                let _ = s.move_selected_layer_down();
                                cx.notify();
                            });
                        })
                        .child(icon_box(IconName::ChevronDown)),
                )
                .child(
                    div()
                        .cursor_pointer()
                        .p_0p5()
                        .rounded_sm()
                        .hover(|s| s.bg(ae::danger()).text_color(ae::white()))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_del_prop.update(cx, |s, cx| {
                                let _ = s.delete_selected_layer();
                                cx.notify();
                            });
                        })
                        .child(icon_box(IconName::Trash)),
                );
        }

        let mut root = div()
            .id("properties_panel")
            .test_support()
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if !event.dragging() {
                    if this.scrub_prop.is_some() {
                        this.scrub_prop = None;
                        this.scrub_last_x = None;
                        this.scrub_moved = false;
                    }
                    return;
                }
                if let (Some(prop), Some(last_x)) = (this.scrub_prop.clone(), this.scrub_last_x) {
                    let curr_x = event.position.x / px(1.0);
                    let dx = curr_x - last_x;
                    if dx.abs() >= 1.0 {
                        this.apply_scrub_delta(&prop, dx, cx);
                        this.scrub_last_x = Some(curr_x);
                        this.scrub_moved = true;
                    }
                }
                // Gradient stop drag: absolute offset along the bar.
                // Coalesced: sub-pixel packets (high-polling mice) skip the
                // commit when the quantized offset hasn't moved.
                if let Some(drag) = this.gradient_drag.clone() {
                    let prefix = drag.target.id_prefix();
                    if let Some((ox, w)) =
                        this.gradient_bar_bounds.get(&format!("gradient_bar_{prefix}")).copied()
                    {
                        let mx = event.position.x / px(1.0);
                        let t = ((mx - ox) / w.max(1.0)).clamp(0.0, 1.0);
                        let target = drag.target.clone();
                        let idx = drag.index;
                        // Coalesce sub-pixel packets: commit only on movement
                        // (NaN initial offset always commits the first move).
                        if drag.last_t.is_nan() || (t - drag.last_t).abs() >= 0.002 {
                            let at = this.state.update(cx, |s, _| match &target {
                                GradientTarget::Effect { layer_id, eff_id } => {
                                    s.move_effect_gradient_stop(layer_id, eff_id, idx, t)
                                }
                                GradientTarget::Fill { layer_id, key } => {
                                    s.move_fill_gradient_stop(layer_id, key, idx, t)
                                }
                            });
                            if let Ok(at) = at {
                                match &target {
                                    GradientTarget::Effect { eff_id, .. } => {
                                        this.gradient_stop.insert(eff_id.clone(), at);
                                    }
                                    GradientTarget::Fill { key, .. } => {
                                        this.color_picker_gradient_stop.insert(key.clone(), at);
                                    }
                                }
                                if let Some(d) = this.gradient_drag.as_mut() {
                                    d.index = at;
                                    d.moved = true;
                                    d.last_t = t;
                                }
                                let s = this.state.clone();
                                s.update(cx, |_, cx| cx.notify());
                                cx.notify();
                            }
                        }
                    }
                }
                // Curve point drag: absolute position in plot space.
                if let Some(drag) = this.curve_drag.clone() {
                    if let Some((ox, oy, w, h)) =
                        this.curve_bounds.get(&drag.key).copied()
                    {
                        let mx = event.position.x / px(1.0);
                        let my = event.position.y / px(1.0);
                        let t = ((mx - ox) / w.max(1.0)).clamp(0.0, 1.0);
                        let v = (1.0 - (my - oy) / h.max(1.0)).clamp(0.0, 1.0) * drag.y_max;
                        let target = drag.target.clone();
                        let idx = drag.index;
                        let at = this.state.update(cx, |s, _| match &target {
                            CurveTarget::StrokeProfile { layer_id } => {
                                s.set_shape_profile_point(layer_id, idx, t, v)
                            }
                            CurveTarget::EffectCurve { layer_id, eff_id } => {
                                s.set_effect_curve_point(layer_id, eff_id, idx, t, v)
                            }
                        });
                        if let Ok(at) = at {
                            this.curve_selected.insert(drag.key.clone(), at);
                            if let Some(d) = this.curve_drag.as_mut() {
                                d.index = at;
                                d.moved = true;
                            }
                            let s = this.state.clone();
                            s.update(cx, |_, cx| cx.notify());
                            cx.notify();
                        }
                    }
                }
                // Color picker drag: serviced here so fast drags that leave
                // the small SV/slider hit areas keep tracking (the
                // per-element handlers drop those packets, which reads as
                // sticking then jumping). Coalescing lives in `drag_to`.
                if let Some(ed) = this.color_drag.clone() {
                    crate::color_editor::InspectorColorPicker::service_move(
                        &ed,
                        event.position,
                        window,
                        cx,
                    );
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _event, window, cx| {
                // Click (no drag movement) on a value field opens keyboard
                // entry After Effects-style; a real drag just ends the scrub.
                if let Some(prop) = this.scrub_prop.take() {
                    this.scrub_last_x = None;
                    let was_drag = std::mem::replace(&mut this.scrub_moved, false);
                    if !was_drag {
                        this.begin_value_edit(&prop, window, cx);
                    }
                }
                // A gradient diamond press without movement is a click, not
                // a drag: undo the mousedown checkpoint so clicks leave the
                // undo stack untouched. Same for curve points.
                if let Some(drag) = this.gradient_drag.take() {
                    if !drag.moved {
                        let s = this.state.clone();
                        s.update(cx, |s, _| s.undo());
                    }
                }
                if let Some(drag) = this.curve_drag.take() {
                    if !drag.moved {
                        let s = this.state.clone();
                        s.update(cx, |s, _| s.undo());
                    }
                }
                // Dropping a color drag ends the gesture (the editor's own
                // up handlers cover releases over its controls; this covers
                // releases anywhere else in the panel).
                if let Some(ed) = this.color_drag.take() {
                    crate::color_editor::InspectorColorPicker::end_drag(&ed, cx);
                }
                let s = this.state.clone();
                s.update(cx, |s, cx| {
                    s.preview_fast = false;
                    cx.notify();
                });
            }))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.scrub_prop = None;
                this.scrub_last_x = None;
                this.scrub_moved = false;
                this.gradient_drag = None;
                this.curve_drag = None;
                if let Some(ed) = this.color_drag.take() {
                    crate::color_editor::InspectorColorPicker::end_drag(&ed, cx);
                }
                let s = this.state.clone();
                s.update(cx, |s, cx| {
                    s.preview_fast = false;
                    cx.notify();
                });
            }))
            // Header (AE inspector chrome: layer dot + name + type).
            .child(
                h_flex()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(ae::border())
                    .bg(ae::panel())
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(icon_box(IconName::Layers))
                            .child(div().font_semibold().text_xs().text_color(ae::text()).child(header_title)),
                    )
                    .child(header_actions),
            )
            // Inspector fields (scrolls both ways: narrow docks never clip).
            .child(
                v_flex()
                    .id("properties_inspector")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .overflow_x_scroll()
                    .px_2()
                    .pb_3()
                    .gap_1p5()
                    .children(if let Some(layer) = selected_layer {
                        // Local transform values at the playhead, folded
                        // through modifier graphs/links so the inspector
                        // matches what the viewer draws.
                        let current_tc = state.clock.timecode();
                        let anchor = state.get_layer_live_vec2(&layer.id, "transform.anchor_point");
                        let pos = state.get_layer_live_vec2(&layer.id, "transform.position");
                        let sc = state.get_layer_live_vec2(&layer.id, "transform.scale");
                        let rot = state.get_layer_property_live_value(&layer.id, "transform.rotation");
                        let op = layer.opacity.evaluate_at(&current_tc).clamp(0.0, 100.0);

                        let s_anchor_mx = self.state.clone();
                        let s_anchor_px = self.state.clone();
                        let s_anchor_my = self.state.clone();
                        let s_anchor_py = self.state.clone();

                        let s_pos_mx = self.state.clone();
                        let s_pos_px = self.state.clone();
                        let s_pos_my = self.state.clone();
                        let s_pos_py = self.state.clone();

                        let s_scale_mx = self.state.clone();
                        let s_scale_px = self.state.clone();
                        let s_scale_my = self.state.clone();
                        let s_scale_py = self.state.clone();

                        let s_rot_m = self.state.clone();
                        let s_rot_p = self.state.clone();

                        let s_op_m = self.state.clone();
                        let s_op_p = self.state.clone();

                        let s_vis = self.state.clone();
                        let s_solo = self.state.clone();

                        let chroma_picker_state = chroma_color_picker.clone();
                        let tint_black_picker_state = tint_black_color_picker.clone();
                        let tint_white_picker_state = tint_white_color_picker.clone();
                        let shadow_picker_state = shadow_color_picker.clone();
                        // Applied-effect cards start expanded; explicit user
                        // collapse choices stick via fx_collapsed.
                        let effects_list = render_applied_effects(
                            &self.state,
                            layer,
                            &panel_entity,
                            &chroma_picker_state,
                            &tint_black_picker_state,
                            &tint_white_picker_state,
                            &shadow_picker_state,
                            self.shader_editor_open.clone(),
                            self.shader_editor.clone(),
                            &fx_wheels,
                            &PropUi {
                                vec_link: self.vec_link.clone(),
                                gradient_stop: self.gradient_stop.clone(),
                                curve_selected: self.curve_selected.clone(),
                            },
                            &fx_selects,
                            &fx_enums,
                            &stock_bal_cats,
                            &self.fx_collapsed,
                            &self.fx_group_collapsed,
                            &self.fx_drag,
                            &self.fx_hover,
                            cx,
                        );

                        let mut props_items: Vec<AnyElement> = Vec::new();

                        // --- Source-Specific Properties Section ---
                        match &layer.source {
                            LayerSource::Solid { color, width, height, .. } => {
                                let c = color.value;
                                let w = *width;
                                let h = *height;
                                let lid_c = layer.id.clone();
                                let s_swatch = self.state.clone();

                                let hex_code = format!("#{:02X}{:02X}{:02X}", (c.r * 255.0) as u8, (c.g * 255.0) as u8, (c.b * 255.0) as u8);

                                let presets = [
                                    ("#EF4444", Color::from_hex("#EF4444").unwrap()),
                                    ("#10B981", Color::from_hex("#10B981").unwrap()),
                                    ("#3B82F6", Color::from_hex("#3B82F6").unwrap()),
                                    ("#F59E0B", Color::from_hex("#F59E0B").unwrap()),
                                    ("#8B5CF6", Color::from_hex("#8B5CF6").unwrap()),
                                    ("#06B6D4", Color::from_hex("#06B6D4").unwrap()),
                                    ("#FFFFFF", Color::WHITE),
                                    ("#121316", Color::from_hex("#121316").unwrap()),
                                ];

                                let mut palette_row = h_flex().gap_1().items_center();
                                for (hex_str, col_val) in presets {
                                    let s_p = s_swatch.clone();
                                    let lid_p = lid_c.clone();
                                    palette_row = palette_row.child(
                                        div()
                                            .id(SharedString::from(format!("solid_color_preset_{hex_str}")))
                                            .test_support()
                                            .cursor_pointer()
                                            .w(px(14.))
                                            .h(px(14.))
                                            .rounded_sm()
                                            .bg(Rgba { r: col_val.r, g: col_val.g, b: col_val.b, a: 1.0 })
                                            .border_1()
                                            .border_color(if hex_str == hex_code { cx.theme().primary } else { cx.theme().border })
                                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                s_p.update(cx, |s, cx| {
                                                    let _ = s.set_layer_solid_color(&lid_p, col_val);
                                                    cx.notify();
                                                });
                                            })
                                    );
                                }

                                let solid_model_grad = self.state.read(cx).layer_fill_gradient(&lid_c, "solid_color");
                                let solid_mode = self.color_picker_mode.get("solid_color").map(|s| s.as_str()).unwrap_or(if solid_model_grad.is_some() { "gradient" } else if c.a <= 0.0 { "none" } else { "color" });
                                let is_solid_active = self.active_color_picker.as_deref() == Some("solid_color");
                                let p_solid_picker = panel_entity.clone();
                                let p_src = panel_entity.clone();

                                let solid_dialog: Option<AnyElement> = if is_solid_active {
                                    Some(render_three_mode_color_picker("solid_color", c, self, &panel_entity, &self.state, &solid_color_editor, &grad_stop_editor, cx).into_any_element())
                                } else {
                                    None
                                };

                                let solid_body = v_flex()
                                    .id("solid_properties_section")
                                    .test_support()
                                    .gap_2()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .justify_between()
                                            .text_xs()
                                            .border_b_1()
                                            .border_color(cx.theme().border)
                                            .child(
                                                h_flex()
                                                    .gap_2()
                                                    .items_center()
                                                    .child(property_stopwatch(&self.state, &layer.id, "solid.color", color.is_animated(), cx))
                                                    .child(div().text_color(ae::dim()).child("Color:"))
                                                    .child({
                                                        let solid_ed = solid_color_editor.clone();
                                                        render_color_swatch(
                                                            "solid_color_swatch",
                                                            c,
                                                            solid_mode,
                                                            solid_model_grad.clone(),
                                                            is_solid_active,
                                                            cx,
                                                            move |_event, window, cx| {
                                                                let opening = p_solid_picker.read(cx).active_color_picker.as_deref() != Some("solid_color");
                                                                p_solid_picker.update(cx, |this, cx| {
                                                                    this.active_color_picker = if opening {
                                                                        Some("solid_color".to_string())
                                                                    } else {
                                                                        None
                                                                    };
                                                                    cx.notify();
                                                                });
                                                                if opening {
                                                                    solid_ed.update(cx, |ed, cx| {
                                                                        ed.snapshot_orig(c);
                                                                        cx.notify();
                                                                    });
                                                                    InspectorColorPicker::sync_inputs(&solid_ed, None, window, cx);
                                                                }
                                                            },
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .id("solid_color_hex")
                                                            .test_support()
                                                            .font_semibold()
                                                            .text_color(ae::text())
                                                            .child(hex_code),
                                                    )
                                            )
                                    )
                                    .children(solid_dialog)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .justify_between()
                                            .text_xs()
                                            .child(div().text_color(ae::dim()).child("Native Size:"))
                                            .child(
                                                div()
                                                    .font_medium()
                                                    .text_color(ae::text())
                                                    .child(format!("{w} × {h} px")),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .justify_between()
                                            .text_xs()
                                            .child(div().text_color(ae::dim()).child("Presets:"))
                                            .child(palette_row),
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .justify_between()
                                            .text_xs()
                                            .child(div().text_color(ae::dim()).child("Dimensions:"))
                                            .child(
                                                h_flex()
                                                    .gap_1()
                                                    .items_center()
                                                    .child(scrub_field(
                                                        "solid_dim_w",
                                                        "solid_w".to_string(),
                                                        format!("{w} px"),
                                                        None,
                                                        None,
                                                        &self.state,
                                                        &panel_entity,
                                                        cx,
                                                        move |_| {},
                                                        move |_| {},
                                                    ))
                                                    .child(scrub_field(
                                                        "solid_dim_h",
                                                        "solid_h".to_string(),
                                                        format!("{h} px"),
                                                        None,
                                                        None,
                                                        &self.state,
                                                        &panel_entity,
                                                        cx,
                                                        move |_| {},
                                                        move |_| {},
                                                    )),
                                            ),
                                    );

                                props_items.push(prop_section(
                                    "solid_source",
                                    format!("Solid Source ({}x{})", w, h),
                                    IconName::Square,
                                    self.source_expanded,
                                    move |cx| {
                                        p_src.update(cx, |this, cx| {
                                            this.source_expanded = !this.source_expanded;
                                            cx.notify();
                                        });
                                    },
                                    cx,
                                    Some(solid_body.into_any_element()),
                                ));
                            }
                            LayerSource::Text {
                                text,
                                font_family,
                                font_size,
                                fill_color,
                                weight,
                                italic,
                                tracking,
                                leading,
                                align: _align,
                                all_caps,
                                stroke_width,
                                stroke_color,
                                baseline_shift,
                                box_width,
                                box_height,
                                underline,
                                small_caps,
                                superscript,
                                subscript,
                                stroke_position: _stroke_position,
                                paint_order: _paint_order,
                                vertical_align: _vertical_align,
                                text_path,
                                ..
                            } => {
                                let lid_t = layer.id.clone();
                                let s_fs = self.state.clone();
                                let _s_col = self.state.clone();
                                let s_typo = self.state.clone();

                                let cur_text = text.value.clone();
                                let cur_fs = font_size.value;
                                let _cur_fam = font_family.clone();
                                let cur_col = fill_color.value;
                                let cur_weight = *weight;
                                let cur_italic = *italic;
                                let cur_tracking = tracking.value;
                                let cur_leading = leading.value;
                                let cur_caps = *all_caps;
                                let cur_stroke_w = stroke_width.value;
                                let cur_stroke = stroke_color.value;
                                let _cur_baseline = baseline_shift.value;
                                let cur_box = box_width.value;
                                let cur_box_h = box_height.value;
                                let cur_underline = *underline;
                                let cur_small_caps = *small_caps;
                                let cur_superscript = *superscript;
                                let cur_subscript = *subscript;

                                let inputs = text_inputs.read(cx);

                                // 2. Font Group Collapsible
                                let (font_open, fill_open, para_open) = (
                                    !self.text_collapsed.contains("font") && !self.text_collapsed.contains("character"),
                                    !self.text_collapsed.contains("fill_stroke") && !self.text_collapsed.contains("stroke"),
                                    !self.text_collapsed.contains("paragraph"),
                                );

                                // Comboboxes for Font Family and Font Style
                                let font_family_cb = if let Some(cb) = self.combobox_states.get("text_font_family") {
                                    div().id("text_font_combobox").test_support().w_full().child(Combobox::new(cb).menu_width(px(260.))).into_any_element()
                                } else {
                                    Input::new(&inputs.font_family).id("text_font_input").w_full().into_any_element()
                                };

                                let font_style_cb = if let Some(cb) = self.combobox_states.get("text_font_style") {
                                    div().id("text_style_combobox").test_support().w_full().child(Combobox::new(cb).menu_width(px(260.))).into_any_element()
                                } else {
                                    div().text_xs().text_color(cx.theme().muted_foreground).child("Regular").into_any_element()
                                };

                                // Style Row: 7 buttons (B, I, U, AB, AA, x², x₂)
                                let s_b = s_typo.clone();
                                let lid_b = lid_t.clone();
                                let s_it = s_typo.clone();
                                let lid_it = lid_t.clone();
                                let s_u = s_typo.clone();
                                let lid_u = lid_t.clone();
                                let s_sc = s_typo.clone();
                                let lid_sc = lid_t.clone();
                                let s_cp = s_typo.clone();
                                let lid_cp = lid_t.clone();
                                let s_sup = s_typo.clone();
                                let lid_sup = lid_t.clone();
                                let s_sub = s_typo.clone();
                                let lid_sub = lid_t.clone();

                                let style_row = h_flex()
                                    .gap_1()
                                    .items_center()
                                    .child(
                                        div()
                                            .id("text_weight_700")
                                            .test_support()
                                            .child(
                                                Button::new("text_weight_btn_700")
                                                    .compact()
                                                    .selected(cur_weight >= 700)
                                                    .child("B")
                                                    .on_click(move |_, _, cx| {
                                                        let new_w = if cur_weight >= 700 { 400 } else { 700 };
                                                        s_b.update(cx, |s, cx| {
                                                            let _ = s.set_layer_font_weight(&lid_b, new_w);
                                                            cx.notify();
                                                        });
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("text_italic_toggle")
                                            .test_support()
                                            .child(
                                                Button::new("text_italic_btn")
                                                    .compact()
                                                    .selected(cur_italic)
                                                    .child("I")
                                                    .on_click(move |_, _, cx| {
                                                        s_it.update(cx, |s, cx| {
                                                            let _ = s.set_layer_italic(&lid_it, !cur_italic);
                                                            cx.notify();
                                                        });
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("text_underline_toggle")
                                            .test_support()
                                            .child(
                                                Button::new("text_underline_btn")
                                                    .compact()
                                                    .selected(cur_underline)
                                                    .child("U")
                                                    .on_click(move |_, _, cx| {
                                                        s_u.update(cx, |s, cx| {
                                                            let _ = s.set_layer_underline(&lid_u, !cur_underline);
                                                            cx.notify();
                                                        });
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("text_small_caps_toggle")
                                            .test_support()
                                            .child(
                                                Button::new("text_small_caps_btn")
                                                    .compact()
                                                    .selected(cur_small_caps)
                                                    .child("AB")
                                                    .on_click(move |_, _, cx| {
                                                        s_sc.update(cx, |s, cx| {
                                                            let _ = s.set_layer_small_caps(&lid_sc, !cur_small_caps);
                                                            cx.notify();
                                                        });
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("text_caps_toggle")
                                            .test_support()
                                            .child(
                                                Button::new("text_caps_btn")
                                                    .compact()
                                                    .selected(cur_caps)
                                                    .child("AA")
                                                    .on_click(move |_, _, cx| {
                                                        s_cp.update(cx, |s, cx| {
                                                            let _ = s.set_layer_caps(&lid_cp, !cur_caps);
                                                            cx.notify();
                                                        });
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("text_superscript_toggle")
                                            .test_support()
                                            .child(
                                                Button::new("text_superscript_btn")
                                                    .compact()
                                                    .selected(cur_superscript)
                                                    .child("x²")
                                                    .on_click(move |_, _, cx| {
                                                        s_sup.update(cx, |s, cx| {
                                                            let _ = s.set_layer_superscript(&lid_sup, !cur_superscript);
                                                            cx.notify();
                                                        });
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("text_subscript_toggle")
                                            .test_support()
                                            .child(
                                                Button::new("text_subscript_btn")
                                                    .compact()
                                                    .selected(cur_subscript)
                                                    .child("x₂")
                                                    .on_click(move |_, _, cx| {
                                                        s_sub.update(cx, |s, cx| {
                                                            let _ = s.set_layer_subscript(&lid_sub, !cur_subscript);
                                                            cx.notify();
                                                        });
                                                    }),
                                            ),
                                    );

                                // 2x2 Numeric Parameter Grid:
                                // Row 1: T (Size) | ↕ (Leading)
                                // Row 2: ↔ (Tracking) | ≡ (Box Width %)
                                let s_fs48 = s_fs.clone();
                                let lid_fs48 = lid_t.clone();
                                let numeric_grid = v_flex()
                                    .gap_1p5()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(div().font_bold().text_xs().text_color(cx.theme().muted_foreground).child("T"))
                                                    .child(ae_blue_scrub_field(
                                                        "text_font_size_scrub",
                                                        "font_size".to_string(),
                                                        format!("{cur_fs:.1}"),
                                                        &self.state,
                                                        &panel_entity,
                                                        cx,
                                                        move |_| {},
                                                        move |_| {},
                                                    ))
                                                    .child(
                                                        div()
                                                            .id("text_font_size_48")
                                                            .test_support()
                                                            .child(
                                                                Button::new("text_fs_btn_48")
                                                                    .compact()
                                                                    .selected((cur_fs - 48.0).abs() < 1.0)
                                                                    .child("48")
                                                                    .on_click(move |_, _, cx| {
                                                                        s_fs48.update(cx, |s, cx| {
                                                                            let _ = s.set_layer_font_size(&lid_fs48, 48.0);
                                                                            cx.notify();
                                                                        });
                                                                    }),
                                                            ),
                                                    ),
                                            )
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child("↕"))
                                                    .child(ae_blue_scrub_field(
                                                        "text_leading_scrub",
                                                        "text_leading:50".to_string(),
                                                        format!("{:.1}", if cur_leading <= 0.0 { 1.2 } else { cur_leading / cur_fs.max(1.0) }),
                                                        &self.state,
                                                        &panel_entity,
                                                        cx,
                                                        move |_| {},
                                                        move |_| {},
                                                    )),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child("↔"))
                                                    .child(ae_blue_scrub_field(
                                                        "text_tracking_scrub",
                                                        "text_tracking:50".to_string(),
                                                        format!("{cur_tracking:.1}"),
                                                        &self.state,
                                                        &panel_entity,
                                                        cx,
                                                        move |_| {},
                                                        move |_| {},
                                                    )),
                                            )
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child("≡"))
                                                    .child(ae_blue_scrub_field(
                                                        "text_box_w_scrub_grid",
                                                        "text_box_w:100".to_string(),
                                                        format!("{:.1}%", if cur_box <= 0.0 { 100.0 } else { cur_box / 6.0 }),
                                                        &self.state,
                                                        &panel_entity,
                                                        cx,
                                                        move |_| {},
                                                        move |_| {},
                                                    )),
                                            ),
                                    );

                                let p_font = panel_entity.clone();
                                let font_group = nested_group(
                                    SharedString::from("text_group_character"),
                                    div().font_semibold().text_color(cx.theme().foreground).child("FONT").into_any_element(),
                                    font_open,
                                    move |cx| {
                                        p_font.update(cx, |this, cx| {
                                            let is_collapsed = this.text_collapsed.contains("font") || this.text_collapsed.contains("character");
                                            if is_collapsed {
                                                this.text_collapsed.remove("font");
                                                this.text_collapsed.remove("character");
                                            } else {
                                                this.text_collapsed.insert("font");
                                                this.text_collapsed.insert("character");
                                            }
                                            cx.notify();
                                        });
                                    },
                                    v_flex()
                                        .gap_2()
                                        .child(font_family_cb)
                                        .child(font_style_cb)
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .justify_between()
                                                .text_xs()
                                                .child(div().text_color(cx.theme().muted_foreground).child("Weight"))
                                                .child(ae_blue_scrub_field(
                                                    "text_font_weight_scrub",
                                                    "font_weight".to_string(),
                                                    format!("{:.1}", cur_weight as f32),
                                                    &self.state,
                                                    &panel_entity,
                                                    cx,
                                                    move |_| {},
                                                    move |_| {},
                                                )),
                                        )
                                        .child(style_row)
                                        .child(numeric_grid)
                                        .into_any_element(),
                                );

                                // 3. Fill & Stroke Group Collapsible
                                let fill_model_grad = self.state.read(cx).layer_fill_gradient(&lid_t, "text_fill");
                                let fill_mode = self.color_picker_mode.get("text_fill").map(|s| s.as_str()).unwrap_or(if fill_model_grad.is_some() { "gradient" } else if cur_col.a <= 0.0 { "none" } else { "color" });
                                let is_fill_active = self.active_color_picker.as_deref() == Some("text_fill");

                                let stroke_model_grad = self.state.read(cx).layer_fill_gradient(&lid_t, "text_stroke");
                                let stroke_mode = self.color_picker_mode.get("text_stroke").map(|s| s.as_str()).unwrap_or(if stroke_model_grad.is_some() { "gradient" } else if cur_stroke_w <= 0.0 || cur_stroke.a <= 0.0 { "none" } else { "color" });
                                let is_stroke_active = self.active_color_picker.as_deref() == Some("text_stroke");

                                let p_swatch_fill = panel_entity.clone();
                                let p_swatch_stroke = panel_entity.clone();

                                let swatches_row = h_flex()
                                    .gap_3()
                                    .items_center()
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .child(property_stopwatch(&self.state, &layer.id, "text.fill_color", fill_color.is_animated(), cx))
                                    .child(property_stopwatch(&self.state, &layer.id, "text.stroke_color", stroke_color.is_animated(), cx))
                                    .child({
                                        let fill_ed = text_fill_editor.clone();
                                        render_color_swatch(
                                            "text_fill_swatch",
                                            cur_col,
                                            fill_mode,
                                            fill_model_grad.clone(),
                                            is_fill_active,
                                            cx,
                                            move |_event, window, cx| {
                                                let opening = p_swatch_fill.read(cx).active_color_picker.as_deref() != Some("text_fill");
                                                p_swatch_fill.update(cx, |this, cx| {
                                                    this.active_color_picker = if opening {
                                                        Some("text_fill".to_string())
                                                    } else {
                                                        None
                                                    };
                                                    cx.notify();
                                                });
                                                if opening {
                                                    fill_ed.update(cx, |ed, cx| {
                                                        ed.snapshot_orig(cur_col);
                                                        cx.notify();
                                                    });
                                                    InspectorColorPicker::sync_inputs(&fill_ed, None, window, cx);
                                                }
                                            },
                                        )
                                    })
                                    .child({
                                        let stroke_ed = text_stroke_editor.clone();
                                        render_color_swatch(
                                            "text_stroke_swatch",
                                            cur_stroke,
                                            stroke_mode,
                                            stroke_model_grad.clone(),
                                            is_stroke_active,
                                            cx,
                                            move |_event, window, cx| {
                                                let opening = p_swatch_stroke.read(cx).active_color_picker.as_deref() != Some("text_stroke");
                                                p_swatch_stroke.update(cx, |this, cx| {
                                                    this.active_color_picker = if opening {
                                                        Some("text_stroke".to_string())
                                                    } else {
                                                        None
                                                    };
                                                    cx.notify();
                                                });
                                                if opening {
                                                    stroke_ed.update(cx, |ed, cx| {
                                                        ed.snapshot_orig(cur_stroke);
                                                        cx.notify();
                                                    });
                                                    InspectorColorPicker::sync_inputs(&stroke_ed, None, window, cx);
                                                }
                                            },
                                        )
                                    });

                                let color_dialog: Option<AnyElement> = if is_fill_active {
                                    Some(render_three_mode_color_picker("text_fill", cur_col, self, &panel_entity, &self.state, &text_fill_editor, &grad_stop_editor, cx).into_any_element())
                                } else if is_stroke_active {
                                    Some(render_three_mode_color_picker("text_stroke", cur_stroke, self, &panel_entity, &self.state, &text_stroke_editor, &grad_stop_editor, cx).into_any_element())
                                } else {
                                    None
                                };

                                let s_st2 = s_typo.clone();
                                let lid_st2 = lid_t.clone();

                                // Option dropdowns (retained Combobox states,
                                // same pattern as font family/style above).
                                let stroke_pos_combo = if let Some(cb) = self.combobox_states.get("text_stroke_pos") {
                                    div().id("text_stroke_pos_combobox").test_support().w(px(140.)).child(Combobox::new(cb).menu_width(px(260.))).into_any_element()
                                } else {
                                    div().text_xs().text_color(cx.theme().muted_foreground).child("Center").into_any_element()
                                };
                                let paint_order_combo = if let Some(cb) = self.combobox_states.get("text_paint_order") {
                                    div().id("text_paint_order_combobox").test_support().w(px(140.)).child(Combobox::new(cb).menu_width(px(260.))).into_any_element()
                                } else {
                                    div().text_xs().text_color(cx.theme().muted_foreground).child("Fill over Stroke").into_any_element()
                                };

                                let p_fill_stroke = panel_entity.clone();
                                let fill_stroke_group = nested_group(
                                    SharedString::from("text_group_fill_stroke"),
                                    div().font_semibold().text_color(cx.theme().foreground).child("FILL & STROKE").into_any_element(),
                                    fill_open,
                                    move |cx| {
                                        p_fill_stroke.update(cx, |this, cx| {
                                            if !this.text_collapsed.remove("fill_stroke") {
                                                this.text_collapsed.insert("fill_stroke");
                                            }
                                            cx.notify();
                                        });
                                    },
                                    v_flex()
                                        .gap_2()
                                        .child(swatches_row)
                                        .children(color_dialog)
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .justify_between()
                                                .text_xs()
                                                .child(div().text_color(cx.theme().muted_foreground).child("Stroke Width"))
                                                .child(
                                                    h_flex()
                                                        .gap_2()
                                                        .items_center()
                                                        .child(ae_blue_scrub_field(
                                                            "text_stroke_w_scrub",
                                                            "text_stroke_w:50".to_string(),
                                                            format!("{cur_stroke_w:.1}"),
                                                            &self.state,
                                                            &panel_entity,
                                                            cx,
                                                            move |_| {},
                                                            move |_| {},
                                                        ))
                                                        .child(
                                                            div()
                                                                .id("text_stroke_2")
                                                                .test_support()
                                                                .child(
                                                                    Button::new("text_stroke_btn_2")
                                                                        .compact()
                                                                        .selected((cur_stroke_w - 2.0).abs() < 0.1)
                                                                        .child("2px")
                                                                        .on_click(move |_, _, cx| {
                                                                            s_st2.update(cx, |s, cx| {
                                                                                let _ = s.set_layer_text_scalar(&lid_st2, "stroke_width", 2.0);
                                                                                cx.notify();
                                                                            });
                                                                        }),
                                                                ),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .justify_between()
                                                .text_xs()
                                                .child(div().text_color(cx.theme().muted_foreground).child("Position"))
                                                .child(stroke_pos_combo),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .justify_between()
                                                .text_xs()
                                                .child(div().text_color(cx.theme().muted_foreground).child("Paint Order"))
                                                .child(paint_order_combo),
                                        )
                                        .into_any_element(),
                                );

                                // 4. Paragraph Group Collapsible
                                let align_combo = if let Some(cb) = self.combobox_states.get("text_align") {
                                    div().id("text_align_combobox").test_support().w(px(140.)).child(Combobox::new(cb).menu_width(px(260.))).into_any_element()
                                } else {
                                    div().text_xs().text_color(cx.theme().muted_foreground).child("Left").into_any_element()
                                };
                                let vert_combo = if let Some(cb) = self.combobox_states.get("text_vert") {
                                    div().id("text_vert_combobox").test_support().w(px(140.)).child(Combobox::new(cb).menu_width(px(260.))).into_any_element()
                                } else {
                                    div().text_xs().text_color(cx.theme().muted_foreground).child("Top").into_any_element()
                                };
                                let p_para = panel_entity.clone();
                                let para_group = nested_group(
                                    SharedString::from("text_group_paragraph"),
                                    div().font_semibold().text_color(cx.theme().foreground).child("PARAGRAPH").into_any_element(),
                                    para_open,
                                    move |cx| {
                                        p_para.update(cx, |this, cx| {
                                            if !this.text_collapsed.remove("paragraph") {
                                                this.text_collapsed.insert("paragraph");
                                            }
                                            cx.notify();
                                        });
                                    },
                                    v_flex()
                                        .gap_2()
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .justify_between()
                                                .text_xs()
                                                .child(div().text_color(cx.theme().muted_foreground).child("Horizontal Alignment"))
                                                .child(align_combo),
                                        )
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .justify_between()
                                                .text_xs()
                                                .child(div().text_color(cx.theme().muted_foreground).child("Vertical Alignment"))
                                                .child(vert_combo),
                                        )
                                        .into_any_element(),
                                );

                                // 5. Path Group Collapsible
                                let p_path = panel_entity.clone();
                                let path_group = nested_group(
                                    SharedString::from("text_group_path"),
                                    div().font_semibold().text_color(cx.theme().foreground).child("PATH").into_any_element(),
                                    !self.text_collapsed.contains("path"),
                                    move |cx| {
                                        p_path.update(cx, |this, cx| {
                                            if !this.text_collapsed.remove("path") {
                                                this.text_collapsed.insert("path");
                                            }
                                            cx.notify();
                                        });
                                    },
                                    {
                                        let s_tp = self.state.clone();
                                        let lid_tp = lid_t.clone();
                                        let has_path = text_path.is_some();
                                        let count = text_path.as_ref().map(|p| p.points.len()).unwrap_or(0);
                                        h_flex()
                                            .gap_1()
                                            .items_center()
                                            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(
                                                if has_path {
                                                    format!("Text path: {count} pts (Pen adds points)")
                                                } else {
                                                    "Text path: none (select + Pen clicks to draw)".to_string()
                                                },
                                            ))
                                            .child(
                                                div()
                                                    .id("text_path_clear")
                                                    .test_support()
                                                    .child(
                                                        Button::new("text_clear_path_btn")
                                                            .compact()
                                                            .child("Clear")
                                                            .on_click(move |_, _, cx| {
                                                                s_tp.update(cx, |s, cx| {
                                                                    let _ = s.clear_text_path(&lid_tp);
                                                                    cx.notify();
                                                                });
                                                            }),
                                                    ),
                                            )
                                            .into_any_element()
                                    },
                                );

                                let p_src = panel_entity.clone();
                                let text_body = v_flex()
                                    .id("text_properties_section")
                                    .test_support()
                                    .gap_3()
                                    // Header: red icon + Text
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(div().w(px(10.)).h(px(10.)).rounded_xs().bg(ae::danger()))
                                            .child(div().font_bold().text_sm().text_color(cx.theme().foreground).child("Text")),
                                    )
                                    // Source Text
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(property_stopwatch(&self.state, &layer.id, "text.source", text.is_animated(), cx))
                                                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child("Source Text")),
                                            )
                                            .child(Input::new(&inputs.text).id("text_content_input").w_full())
                                    )
                                    // Box Size
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .justify_between()
                                            .text_xs()
                                            .border_b_1()
                                            .border_color(cx.theme().border)
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(property_stopwatch(&self.state, &layer.id, "text.box_width", box_width.is_animated(), cx))
                                                    .child(div().text_color(cx.theme().muted_foreground).child("Box Size")),
                                            )
                                            .child(
                                                h_flex()
                                                    .gap_2()
                                                    .items_center()
                                                    .child(ae_blue_scrub_field(
                                                        "text_box_w_scrub",
                                                        "text_box_w:100".to_string(),
                                                        format!("{:.1}", if cur_box <= 0.0 { 600.0 } else { cur_box }),
                                                        &self.state,
                                                        &panel_entity,
                                                        cx,
                                                        move |_| {},
                                                        move |_| {},
                                                    ))
                                                    .child(ae_blue_scrub_field(
                                                        "text_box_h_scrub",
                                                        "text_box_h:100".to_string(),
                                                        format!("{:.1}", if cur_box_h <= 0.0 { 200.0 } else { cur_box_h }),
                                                        &self.state,
                                                        &panel_entity,
                                                        cx,
                                                        move |_| {},
                                                        move |_| {},
                                                    )),
                                            ),
                                    )
                                    // FONT group
                                    .child(font_group)
                                    // FILL & STROKE group
                                    .child(fill_stroke_group)
                                    // PARAGRAPH group
                                    .child(para_group)
                                    // PATH group
                                    .child(path_group);

                                let text_section = prop_section(
                                    "text_source",
                                    format!("Typography & Text (\"{}\")", cur_text),
                                    IconName::Type,
                                    self.source_expanded,
                                    move |cx| {
                                        p_src.update(cx, |this, cx| {
                                            this.source_expanded = !this.source_expanded;
                                            cx.notify();
                                        });
                                    },
                                    cx,
                                    Some(text_body.into_any_element()),
                                );
                                props_items.push(text_section);
                            }
                            LayerSource::Shape { shape_type } => {
                                match shape_type {
                                    ShapeType::Rectangle { width, height, corner_radius, fill, stroke, stroke_width, size_linked, stroke_position, line_cap, line_join, dash, dash_gap, dash_offset, width_profile, .. } => {
                                        let w = width.value;
                                        let h = height.value;
                                        let cr = corner_radius.value;
                                        let linked = *size_linked;
                                        let s_link = self.state.clone();

                                        let rect_body = v_flex()
                                            .id("shape_properties_section")
                                            .test_support()
                                            .gap_2()
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .text_xs()
                                                    .child(
                                                        h_flex()
                                                            .gap_1()
                                                            .items_center()
                                                            .child(
                                                                div()
                                                                    .id("rect_size_link")
                                                                    .test_support()
                                                                    .cursor_pointer()
                                                                    .p_0p5()
                                                                    .rounded_sm()
                                                                    .hover(|s| s.bg(cx.theme().muted))
                                                                    .text_color(if linked { cx.theme().primary } else { cx.theme().muted_foreground })
                                                                    .child(icon_box(IconName::Link))
                                                                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                                        s_link.update(cx, |s, cx| {
                                                                            if let Some(lid) = s.selected_layer_id.clone() {
                                                                                let _ = s.set_layer_shape_size_linked(&lid, !linked);
                                                                                cx.notify();
                                                                            }
                                                                        });
                                                                    }),
                                                            )
                                                            .child(div().text_color(cx.theme().muted_foreground).child("Size")),
                                                    )
                                                    .child(
                                                        h_flex()
                                                            .gap_1()
                                                            .items_center()
                                                            .child(scrub_field(
                                                                "rect_w_field",
                                                                "rect_w".to_string(),
                                                                format!("{w:.1}"),
                                                                None,
                                                                None,
                                                                &self.state,
                                                                &panel_entity,
                                                                cx,
                                                                move |_| {},
                                                                move |_| {},
                                                            ))
                                                            .child(scrub_field(
                                                                "rect_h_field",
                                                                "rect_h".to_string(),
                                                                format!("{h:.1}"),
                                                                None,
                                                                None,
                                                                &self.state,
                                                                &panel_entity,
                                                                cx,
                                                                move |_| {},
                                                                move |_| {},
                                                            )),
                                                    ),
                                            )
                                            .children(shape_fill_row(
                                                fill,
                                                &layer.id,
                                                "shape_fill_swatch",
                                                &self.state,
                                                &panel_entity,
                                                self,
                                                shape_fill_editor.clone(),
                                                &grad_stop_editor,
                                                cx,
                                            ))
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .text_xs()
                                                    .child(div().text_color(cx.theme().muted_foreground).child("Corner Radius"))
                                                    .child(scrub_field(
                                                        "rect_cr_field",
                                                        "rect_cr".to_string(),
                                                        format!("{cr:.0} px"),
                                                        None,
                                                        None,
                                                        &self.state,
                                                        &panel_entity,
                                                        cx,
                                                        move |_| {},
                                                        move |_| {},
                                                    )),
                                            )
                                            .children(shape_stroke_rows(
                                                stroke,
                                                stroke_width,
                                                &shape_stroke_editor,
                                                &self.state,
                                                &layer.id,
                                                &panel_entity,
                                                cx,
                                            ));

                                        let p_src = panel_entity.clone();
                                        let rect_section = prop_section(
                                            "shape_source",
                                            "Rectangle Shape Geometry".to_string(),
                                            IconName::Square,
                                            self.source_expanded,
                                            move |cx| {
                                                p_src.update(cx, |this, cx| {
                                                    this.source_expanded = !this.source_expanded;
                                                    cx.notify();
                                                });
                                            },
                                            cx,
                                            Some(rect_body.into_any_element()),
                                        );
                                        props_items.push(rect_section);
                                        {
                                            let p_stroke = panel_entity.clone();
                                            props_items.push(shape_stroke_section(
                                                &self.state,
                                                &panel_entity,
                                                layer,
                                                line_cap,
                                                line_join,
                                                stroke_position,
                                                dash,
                                                dash_gap,
                                                dash_offset,
                                                self.stroke_section_expanded,
                                                move |cx| {
                                                    p_stroke.update(cx, |this, cx| {
                                                        this.stroke_section_expanded = !this.stroke_section_expanded;
                                                        cx.notify();
                                                    });
                                                },
                                                cx,
                                            ));
                                        }
                                        {
                                            let p_prof = panel_entity.clone();
                                            props_items.push(shape_profile_section(
                                                &self.state,
                                                &panel_entity,
                                                self,
                                                layer,
                                                width_profile,
                                                self.profile_section_expanded,
                                                move |cx| {
                                                    p_prof.update(cx, |this, cx| {
                                                        this.profile_section_expanded = !this.profile_section_expanded;
                                                        cx.notify();
                                                    });
                                                },
                                                cx,
                                            ));
                                        }
                                    }
                                    ShapeType::Ellipse { radius_x, radius_y, fill, stroke, stroke_width, size_linked, stroke_position, line_cap, line_join, dash, dash_gap, dash_offset, width_profile, .. } => {
                                        let rx = radius_x.value;
                                        let ry = radius_y.value;
                                        let linked = *size_linked;
                                        let s_link = self.state.clone();

                                        let ellipse_body = v_flex()
                                            .id("shape_properties_section")
                                            .test_support()
                                            .gap_2()
                                            .child(
                                                h_flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .text_xs()
                                                    .child(
                                                        h_flex()
                                                            .gap_1()
                                                            .items_center()
                                                            .child(
                                                                div()
                                                                    .id("ellipse_size_link")
                                                                    .test_support()
                                                                    .cursor_pointer()
                                                                    .p_0p5()
                                                                    .rounded_sm()
                                                                    .hover(|s| s.bg(cx.theme().muted))
                                                                    .text_color(if linked { cx.theme().primary } else { cx.theme().muted_foreground })
                                                                    .child(icon_box(IconName::Link))
                                                                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                                        s_link.update(cx, |s, cx| {
                                                                            if let Some(lid) = s.selected_layer_id.clone() {
                                                                                let _ = s.set_layer_shape_size_linked(&lid, !linked);
                                                                                cx.notify();
                                                                            }
                                                                        });
                                                                    }),
                                                            )
                                                            .child(div().text_color(cx.theme().muted_foreground).child("Size")),
                                                    )
                                                    .child(
                                                        h_flex()
                                                            .gap_1()
                                                            .items_center()
                                                            .child(scrub_field(
                                                                "ellipse_sw_field",
                                                                "ellipse_sw".to_string(),
                                                                format!("{:.1}", rx * 2.0),
                                                                None,
                                                                None,
                                                                &self.state,
                                                                &panel_entity,
                                                                cx,
                                                                move |_| {},
                                                                move |_| {},
                                                            ))
                                                            .child(scrub_field(
                                                                "ellipse_sh_field",
                                                                "ellipse_sh".to_string(),
                                                                format!("{:.1}", ry * 2.0),
                                                                None,
                                                                None,
                                                                &self.state,
                                                                &panel_entity,
                                                                cx,
                                                                move |_| {},
                                                                move |_| {},
                                                            )),
                                                    ),
                                            )
                                            .children(shape_fill_row(
                                                fill,
                                                &layer.id,
                                                "ellipse_fill_swatch",
                                                &self.state,
                                                &panel_entity,
                                                self,
                                                shape_fill_editor.clone(),
                                                &grad_stop_editor,
                                                cx,
                                            ))
                                            .children(shape_stroke_rows(
                                                stroke,
                                                stroke_width,
                                                &shape_stroke_editor,
                                                &self.state,
                                                &layer.id,
                                                &panel_entity,
                                                cx,
                                            ));

                                        let p_src = panel_entity.clone();
                                        let ellipse_section = prop_section(
                                            "shape_source",
                                            "Ellipse Shape Geometry".to_string(),
                                            IconName::Circle,
                                            self.source_expanded,
                                            move |cx| {
                                                p_src.update(cx, |this, cx| {
                                                    this.source_expanded = !this.source_expanded;
                                                    cx.notify();
                                                });
                                            },
                                            cx,
                                            Some(ellipse_body.into_any_element()),
                                        );
                                        props_items.push(ellipse_section);
                                        {
                                            let p_stroke = panel_entity.clone();
                                            props_items.push(shape_stroke_section(
                                                &self.state,
                                                &panel_entity,
                                                layer,
                                                line_cap,
                                                line_join,
                                                stroke_position,
                                                dash,
                                                dash_gap,
                                                dash_offset,
                                                self.stroke_section_expanded,
                                                move |cx| {
                                                    p_stroke.update(cx, |this, cx| {
                                                        this.stroke_section_expanded = !this.stroke_section_expanded;
                                                        cx.notify();
                                                    });
                                                },
                                                cx,
                                            ));
                                        }
                                        {
                                            let p_prof = panel_entity.clone();
                                            props_items.push(shape_profile_section(
                                                &self.state,
                                                &panel_entity,
                                                self,
                                                layer,
                                                width_profile,
                                                self.profile_section_expanded,
                                                move |cx| {
                                                    p_prof.update(cx, |this, cx| {
                                                        this.profile_section_expanded = !this.profile_section_expanded;
                                                        cx.notify();
                                                    });
                                                },
                                                cx,
                                            ));
                                        }
                                    }
                                    ShapeType::Path { path_data, fill, stroke, stroke_width, stroke_position, line_cap, line_join, dash, dash_gap, dash_offset, width_profile, .. } => {
                                        let path_body = v_flex()
                                            .id("shape_properties_section")
                                            .test_support()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(format!("Path: {}", if path_data.len() > 40 { format!("{}...", &path_data[..40]) } else { path_data.clone() })),
                                            )
                                            .children(shape_fill_row(
                                                fill,
                                                &layer.id,
                                                "path_fill_swatch",
                                                &self.state,
                                                &panel_entity,
                                                self,
                                                shape_fill_editor.clone(),
                                                &grad_stop_editor,
                                                cx,
                                            ));
                                        let path_body = path_body.children(shape_stroke_rows(
                                            stroke,
                                            stroke_width,
                                            &shape_stroke_editor,
                                            &self.state,
                                            &layer.id,
                                            &panel_entity,
                                            cx,
                                        ));
                                        // Trim lives in the STROKE section below
                                        // (Add Trim Path button, then bound
                                        // Start/End/Offset rows).
                                        let p_src = panel_entity.clone();
                                        let path_section = prop_section(
                                            "shape_source",
                                            "Vector Pen Path".to_string(),
                                            IconName::Pen,
                                            self.source_expanded,
                                            move |cx| {
                                                p_src.update(cx, |this, cx| {
                                                    this.source_expanded = !this.source_expanded;
                                                    cx.notify();
                                                });
                                            },
                                            cx,
                                            Some(path_body.into_any_element()),
                                        );
                                        props_items.push(path_section);
                                        {
                                            let p_stroke = panel_entity.clone();
                                            props_items.push(shape_stroke_section(
                                                &self.state,
                                                &panel_entity,
                                                layer,
                                                line_cap,
                                                line_join,
                                                stroke_position,
                                                dash,
                                                dash_gap,
                                                dash_offset,
                                                self.stroke_section_expanded,
                                                move |cx| {
                                                    p_stroke.update(cx, |this, cx| {
                                                        this.stroke_section_expanded = !this.stroke_section_expanded;
                                                        cx.notify();
                                                    });
                                                },
                                                cx,
                                            ));
                                        }
                                        {
                                            let p_prof = panel_entity.clone();
                                            props_items.push(shape_profile_section(
                                                &self.state,
                                                &panel_entity,
                                                self,
                                                layer,
                                                width_profile,
                                                self.profile_section_expanded,
                                                move |cx| {
                                                    p_prof.update(cx, |this, cx| {
                                                        this.profile_section_expanded = !this.profile_section_expanded;
                                                        cx.notify();
                                                    });
                                                },
                                                cx,
                                            ));
                                        }
                                    }
                                }
                            }
                            LayerSource::Image { asset_id } => {
                                let asset = state.project.get_asset(asset_id);
                                let asset_name = asset.map(|a| a.name.clone()).unwrap_or_else(|| asset_id.clone());
                                let path_str = asset.map(|a| a.path.to_string_lossy().to_string()).unwrap_or_default();
                                let media_body = v_flex()
                                    .id("media_properties_section")
                                    .test_support()
                                    .gap_1p5()
                                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(path_str));

                                let p_src = panel_entity.clone();
                                let media_section = prop_section(
                                    "media_source",
                                    format!("Image: {asset_name}"),
                                    IconName::Film,
                                    self.source_expanded,
                                    move |cx| {
                                        p_src.update(cx, |this, cx| {
                                            this.source_expanded = !this.source_expanded;
                                            cx.notify();
                                        });
                                    },
                                    cx,
                                    Some(media_body.into_any_element()),
                                );
                                props_items.push(media_section);
                            }
                            LayerSource::Video { asset_id, media_start } => {
                                let asset = state.project.get_asset(asset_id);
                                let asset_name = asset.map(|a| a.name.clone()).unwrap_or_else(|| asset_id.clone());
                                let path_str = asset.map(|a| a.path.to_string_lossy().to_string()).unwrap_or_default();
                                let media_body = v_flex()
                                    .id("media_properties_section")
                                    .test_support()
                                    .gap_1p5()
                                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(format!("Start: {} • File: {}", media_start, path_str)));

                                let p_src = panel_entity.clone();
                                let media_section = prop_section(
                                    "media_source",
                                    format!("Video: {asset_name}"),
                                    IconName::Film,
                                    self.source_expanded,
                                    move |cx| {
                                        p_src.update(cx, |this, cx| {
                                            this.source_expanded = !this.source_expanded;
                                            cx.notify();
                                        });
                                    },
                                    cx,
                                    Some(media_body.into_any_element()),
                                );
                                props_items.push(media_section);
                            }
                            LayerSource::Adjustment => {
                                let adj_body = v_flex()
                                    .id("adjustment_properties_section")
                                    .test_support()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Applies effects and blend modes to all underlying layers."),
                                    );

                                let p_src = panel_entity.clone();
                                let adj_section = prop_section(
                                    "adjustment_source",
                                    "Adjustment Layer".to_string(),
                                    IconName::SlidersHorizontal,
                                    self.source_expanded,
                                    move |cx| {
                                        p_src.update(cx, |this, cx| {
                                            this.source_expanded = !this.source_expanded;
                                            cx.notify();
                                        });
                                    },
                                    cx,
                                    Some(adj_body.into_any_element()),
                                );
                                props_items.push(adj_section);
                            }
                            LayerSource::Null { gizmo, color } => {
                                let current = *gizmo;
                                let gcol = *color;
                                let mut picker = h_flex().gap_1().items_center();
                                for (label, g) in [
                                    ("Arrow", project::NullGizmo::Arrow),
                                    ("Target", project::NullGizmo::Target),
                                    ("Diamond", project::NullGizmo::Diamond),
                                    ("Rotate", project::NullGizmo::Rotate),
                                ] {
                                    let s_g = self.state.clone();
                                    let lid_g = layer.id.clone();
                                    picker = picker.child(
                                        div()
                                            .id(SharedString::from(format!("null_gizmo_{label}")))
                                            .cursor_pointer()
                                            .px_2()
                                            .py_1()
                                            .rounded_sm()
                                            .text_xs()
                                            .bg(if current == g { cx.theme().accent } else { cx.theme().muted })
                                            .text_color(if current == g {
                                                cx.theme().accent_foreground
                                            } else {
                                                cx.theme().muted_foreground
                                            })
                                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                s_g.update(cx, |s, cx| {
                                                    let _ = s.set_null_gizmo(&lid_g, g);
                                                    cx.notify();
                                                });
                                            })
                                            .child(label),
                                    );
                                }
                                let null_body = v_flex()
                                    .id("null_properties_section")
                                    .test_support()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Control layer: no pixels. Parent layers to it and link its transform from graphs."),
                                    )
                                    .child(picker)
                                    .child(fx_swatch_row(
                                        &self.state,
                                        &layer.id,
                                        "null_gizmo",
                                        "gizmo_color",
                                        "Gizmo Color",
                                        gcol,
                                        null_gizmo_wheel.as_ref().map(|e| e as &Entity<InspectorColorPicker>),
                                        &panel_entity,
                                        cx,
                                    ));
                                let p_src = panel_entity.clone();
                                let null_section = prop_section(
                                    "null_source",
                                    "Null Layer".to_string(),
                                    IconName::Move,
                                    self.source_expanded,
                                    move |cx| {
                                        p_src.update(cx, |this, cx| {
                                            this.source_expanded = !this.source_expanded;
                                            cx.notify();
                                        });
                                    },
                                    cx,
                                    Some(null_body.into_any_element()),
                                );
                                props_items.push(null_section);
                            }
                            _ => {}
                        }

                        // --- Transform Card ---
                        let s_reset = self.state.clone();
                        let lid_reset = layer.id.clone();
                        let transform_expanded = self.transform_expanded;
                        let mut transform_card = v_flex()
                            .border_b_1()
                            .border_color(ae::border())
                            .child(
                                h_flex()
                                    .px_2()
                                    .py_1()
                                    .bg(ae::panel())
                                    .hover(|s| s.bg(ae::hover()))
                                    .justify_between()
                                    .items_center()
                                    .child(
                                        h_flex()
                                            .id("transform_card_header")
                                            .gap_1p5()
                                            .items_center()
                                            .font_semibold()
                                            .text_xs()
                                            .text_color(if transform_expanded { ae::text() } else { ae::dim() })
                                            .cursor_pointer()
                                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _event: &MouseDownEvent, _window, cx| {
                                                this.transform_expanded = !this.transform_expanded;
                                                cx.notify();
                                            }))
                                            .child(
                                                div()
                                                    .w(px(10.))
                                                    .text_color(if transform_expanded { ae::accent() } else { ae::dim() })
                                                    .child(if transform_expanded { "▾" } else { "▸" }),
                                            )
                                            .child("Transform"),
                                    )
                                    .child(
                                        step_button("Reset", cx, move |cx| {
                                            s_reset.update(cx, |s, cx| {
                                                s.reset_layer_transform(&lid_reset);
                                                cx.notify();
                                            });
                                        })
                                    ),
                            );
                        if transform_expanded {
                            let transform_body = v_flex()
                                .px_2()
                                .py_1p5()
                                .bg(ae::crypt())
                                .gap_1p5()
                                // Anchor Point (X, Y)
                                .child(
                                    h_flex()
                                        .items_center()
                                        .justify_between()
                                        .text_xs()
                                        .child(div().text_color(ae::dim()).child("Anchor"))
                                        .child(
                                            h_flex()
                                                .gap_1()
                                                .items_center()
                                                .child(scrub_field(
                                                    "prop_anchor_x",
                                                    "anchor_x".to_string(),
                                                    format!("X {:.1}", anchor.x),
                                                    None,
                                                    None,
                                                    &self.state,
                                                    &panel_entity,
                                                    cx,
                                                    move |cx| s_anchor_mx.update(cx, |s, cx| { s.nudge_anchor(-10.0, 0.0); cx.notify(); }),
                                                    move |cx| s_anchor_px.update(cx, |s, cx| { s.nudge_anchor(10.0, 0.0); cx.notify(); }),
                                                ))
                                                .child(scrub_field(
                                                    "prop_anchor_y",
                                                    "anchor_y".to_string(),
                                                    format!("Y {:.1}", anchor.y),
                                                    None,
                                                    None,
                                                    &self.state,
                                                    &panel_entity,
                                                    cx,
                                                    move |cx| s_anchor_my.update(cx, |s, cx| { s.nudge_anchor(0.0, -10.0); cx.notify(); }),
                                                    move |cx| s_anchor_py.update(cx, |s, cx| { s.nudge_anchor(0.0, 10.0); cx.notify(); }),
                                                ))
                                                .child(property_stopwatch(&self.state, &layer.id, "transform.anchor_point", layer.transform.anchor_point.is_animated(), cx)),
                                        ),
                                )
                                // Position (X, Y)
                                .child(
                                    h_flex()
                                        .items_center()
                                        .justify_between()
                                        .text_xs()
                                        .child(div().text_color(ae::dim()).child("Position"))
                                        .child(
                                            h_flex()
                                                .gap_1()
                                                .items_center()
                                                .child(scrub_field(
                                                    "prop_pos_x",
                                                    "pos_x".to_string(),
                                                    format!("X {:.1}", pos.x),
                                                    None,
                                                    None,
                                                    &self.state,
                                                    &panel_entity,
                                                    cx,
                                                    move |cx| s_pos_mx.update(cx, |s, cx| { s.nudge_position(-10.0, 0.0); cx.notify(); }),
                                                    move |cx| s_pos_px.update(cx, |s, cx| { s.nudge_position(10.0, 0.0); cx.notify(); }),
                                                ))
                                                .child(scrub_field(
                                                    "prop_pos_y",
                                                    "pos_y".to_string(),
                                                    format!("Y {:.1}", pos.y),
                                                    None,
                                                    None,
                                                    &self.state,
                                                    &panel_entity,
                                                    cx,
                                                    move |cx| s_pos_my.update(cx, |s, cx| { s.nudge_position(0.0, -10.0); cx.notify(); }),
                                                    move |cx| s_pos_py.update(cx, |s, cx| { s.nudge_position(0.0, 10.0); cx.notify(); }),
                                                ))
                                                .child(property_stopwatch(&self.state, &layer.id, "transform.position", layer.transform.position.is_animated(), cx)),
                                        ),
                                )
                                // Scale: uniform single value by default, X/Y when unlinked
                                .child(
                                    h_flex()
                                        .items_center()
                                        .justify_between()
                                        .text_xs()
                                        .child(div().text_color(ae::dim()).child("Scale"))
                                        .child(
                                            h_flex()
                                                .gap_1()
                                                .items_center()
                                                .child({
                                                    let s_link = self.state.clone();
                                                    let lid_link = layer.id.clone();
                                                    let linked = layer.transform.scale_uniform;
                                                    div()
                                                        .id(SharedString::from(format!("scale_link_{}", layer.id)))
                                                        .test_support()
                                                        .cursor_pointer()
                                                        .p_0p5()
                                                        .rounded_sm()
                                                        .text_color(if linked { cx.theme().primary } else { cx.theme().muted_foreground })
                                                        .hover(|s| s.bg(cx.theme().muted))
                                                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                            s_link.update(cx, |s, cx| {
                                                                s.toggle_layer_scale_link(&lid_link);
                                                                cx.notify();
                                                            });
                                                        })
                                                        .child(icon_box(if linked { IconName::Link } else { IconName::Unlink }))
                                                })
                                                .child(if layer.transform.scale_uniform {
                                                    scrub_field(
                                                        "prop_scale_u",
                                                        "scale_u".to_string(),
                                                        format!("{:.1}%", sc.x),
                                                        None,
                                                        None,
                                                        &self.state,
                                                        &panel_entity,
                                                        cx,
                                                        move |cx| s_scale_mx.update(cx, |s, cx| { s.nudge_scale(-10.0, 0.0); cx.notify(); }),
                                                        move |cx| s_scale_px.update(cx, |s, cx| { s.nudge_scale(10.0, 0.0); cx.notify(); }),
                                                    ).into_any_element()
                                                } else {
                                                    h_flex()
                                                        .gap_1()
                                                        .items_center()
                                                        .child(scrub_field(
                                                            "prop_scale_x",
                                                            "scale_x".to_string(),
                                                            format!("{:.1}%", sc.x),
                                                            None,
                                                            None,
                                                            &self.state,
                                                            &panel_entity,
                                                            cx,
                                                            move |cx| s_scale_mx.update(cx, |s, cx| { s.nudge_scale(-10.0, 0.0); cx.notify(); }),
                                                            move |cx| s_scale_px.update(cx, |s, cx| { s.nudge_scale(10.0, 0.0); cx.notify(); }),
                                                        ))
                                                        .child(scrub_field(
                                                            "prop_scale_y",
                                                            "scale_y".to_string(),
                                                            format!("{:.1}%", sc.y),
                                                            None,
                                                            None,
                                                            &self.state,
                                                            &panel_entity,
                                                            cx,
                                                            move |cx| s_scale_my.update(cx, |s, cx| { s.nudge_scale(0.0, -10.0); cx.notify(); }),
                                                            move |cx| s_scale_py.update(cx, |s, cx| { s.nudge_scale(0.0, 10.0); cx.notify(); }),
                                                        ))
                                                        .into_any_element()
                                                })
                                                .child(property_stopwatch(&self.state, &layer.id, "transform.scale", layer.transform.scale.is_animated(), cx)),
                                        ),
                                )
                                // Rotation
                                .child(
                                    h_flex()
                                        .items_center()
                                        .justify_between()
                                        .text_xs()
                                        .child(div().text_color(ae::dim()).child("Rotation"))
                                        .child(
                                            h_flex()
                                                .gap_1()
                                                .items_center()
                                                .child(scrub_field(
                                                    "prop_rotation",
                                                    "rotation".to_string(),
                                                    format!("{:.1}°", rot),
                                                    None,
                                                    None,
                                                    &self.state,
                                                    &panel_entity,
                                                    cx,
                                                    move |cx| s_rot_m.update(cx, |s, cx| { s.nudge_rotation(-15.0); cx.notify(); }),
                                                    move |cx| s_rot_p.update(cx, |s, cx| { s.nudge_rotation(15.0); cx.notify(); }),
                                                ))
                                                .child(property_stopwatch(&self.state, &layer.id, "transform.rotation", layer.transform.rotation.is_animated(), cx)),
                                        ),
                                )
                                // Opacity
                                .child(
                                    h_flex()
                                        .items_center()
                                        .justify_between()
                                        .text_xs()
                                        .child(div().text_color(ae::dim()).child("Opacity"))
                                        .child(
                                            h_flex()
                                                .gap_1()
                                                .items_center()
                                                .child(scrub_field(
                                                    "prop_opacity",
                                                    "opacity".to_string(),
                                                    format!("{:.1}%", op),
                                                    None,
                                                    None,
                                                    &self.state,
                                                    &panel_entity,
                                                    cx,
                                                    move |cx| s_op_m.update(cx, |s, cx| { s.nudge_opacity(-10.0); cx.notify(); }),
                                                    move |cx| s_op_p.update(cx, |s, cx| { s.nudge_opacity(10.0); cx.notify(); }),
                                                ))
                                                .child(property_stopwatch(&self.state, &layer.id, "opacity", layer.opacity.is_animated(), cx)),
                                        ),
                                );
                            transform_card = transform_card.child(transform_body);
                        }

                        // --- Switches & Modes Card ---
                        let p_switches = panel_entity.clone();
                        let s_lock = self.state.clone();
                        let lid_lock = layer.id.clone();
                        let cur_bm = layer.blend_mode;
                        let cur_matte = layer.matte_mode;
                        let is_locked = layer.locked;

                        let switches_body = v_flex()
                            .id("switches_properties_section")
                            .test_support()
                            .gap_2()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .text_xs()
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .bg(if layer.visible { cx.theme().secondary } else { cx.theme().muted })
                                            .text_color(cx.theme().foreground)
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                s_vis.update(cx, |s, cx| {
                                                    s.toggle_selected_layer_visibility();
                                                    cx.notify();
                                                });
                                            })
                                            .child(icon_box(if layer.visible { IconName::Eye } else { IconName::EyeOff }))
                                            .child(if layer.visible { "Visible" } else { "Hidden" }),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .bg(if layer.is_solo() { cx.theme().accent } else { cx.theme().muted })
                                            .text_color(if layer.is_solo() { cx.theme().accent_foreground } else { cx.theme().foreground })
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                s_solo.update(cx, |s, cx| {
                                                    s.toggle_selected_layer_solo();
                                                    cx.notify();
                                                });
                                            })
                                            .child(icon_box(IconName::Sparkles))
                                            .child("Solo"),
                                    )
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .bg(if is_locked { ae::mist().into() } else { cx.theme().muted })
                                            .text_color(if is_locked { ae::c000000().into() } else { cx.theme().muted_foreground })
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                s_lock.update(cx, |s, cx| {
                                                    s.toggle_layer_lock(&lid_lock);
                                                    cx.notify();
                                                });
                                            })
                                            .child(icon_box(IconName::Lock))
                                            .child(if is_locked { "Locked" } else { "Lock" }),
                                    ),
                            )
                            // Blend Mode Row (GPUI Kit Combobox)
                            .child(
                                h_flex()
                                    .items_center()
                                    .justify_between()
                                    .text_xs()
                                    .child(div().text_color(cx.theme().muted_foreground).child("Blend Mode"))
                                    .child(
                                        div()
                                            .id("props_blend_mode_button")
                                            .test_support()
                                            .w(px(140.))
                                            .child({
                                                let bm_key = format!("props_blend_mode_{}", layer.id);
                                                if let Some(cb) = self.combobox_states.get(&bm_key).or_else(|| self.combobox_states.get("props_blend_mode")) {
                                                    Combobox::new(cb).menu_width(px(260.)).into_any_element()
                                                } else {
                                                    div().child(cur_bm.as_str()).into_any_element()
                                                }
                                            }),
                                    ),
                            )
                            // Track Matte Row (GPUI Kit Combobox)
                            .child(
                                h_flex()
                                    .items_center()
                                    .justify_between()
                                    .text_xs()
                                    .child(div().text_color(cx.theme().muted_foreground).child("Track Matte"))
                                    .child(
                                        div()
                                            .id("props_track_matte_button")
                                            .test_support()
                                            .w(px(140.))
                                            .child({
                                                let tm_key = format!("props_track_matte_{}", layer.id);
                                                if let Some(cb) = self.combobox_states.get(&tm_key).or_else(|| self.combobox_states.get("props_track_matte")) {
                                                    Combobox::new(cb).menu_width(px(260.)).into_any_element()
                                                } else {
                                                    div().child(match cur_matte {
                                                        project::TrackMatteMode::None => "No Matte",
                                                        project::TrackMatteMode::Alpha => "Alpha Matte",
                                                        project::TrackMatteMode::AlphaInverted => "Alpha Invert",
                                                        project::TrackMatteMode::Luma => "Luma Matte",
                                                        project::TrackMatteMode::LumaInverted => "Luma Invert",
                                                    }).into_any_element()
                                                }
                                            }),
                                    ),
                            )
                            // Parent Layer Row (GPUI Kit Combobox)
                            .child(
                                h_flex()
                                    .items_center()
                                    .justify_between()
                                    .text_xs()
                                    .child(div().text_color(cx.theme().muted_foreground).child("Parent Layer"))
                                    .child(
                                        div()
                                            .id("props_parent_picker_button")
                                            .test_support()
                                            .w(px(140.))
                                            .child({
                                                let pl_key = format!("props_parent_layer_{}", layer.id);
                                                if let Some(cb) = self.combobox_states.get(&pl_key).or_else(|| self.combobox_states.get("props_parent_layer")) {
                                                    Combobox::new(cb).menu_width(px(260.)).into_any_element()
                                                } else {
                                                    div().child(layer.parent_id.clone().unwrap_or_else(|| "None".to_string())).into_any_element()
                                                }
                                            }),
                                    ),
                            );

                        let switches_card = prop_section(
                            "switches",
                            "Switches & Compositing".to_string(),
                            IconName::Eye,
                            self.switches_expanded,
                            move |cx| {
                                p_switches.update(cx, |this, cx| {
                                    this.switches_expanded = !this.switches_expanded;
                                    cx.notify();
                                });
                            },
                            cx,
                            Some(switches_body.into_any_element()),
                        );

                        // --- Effects Card ---
                        let p_effects = panel_entity.clone();
                        let effects_card = prop_section(
                            "effects",
                            format!("Applied Effects ({})", layer.effects.len()),
                            IconName::SlidersHorizontal,
                            self.effects_expanded,
                            move |cx| {
                                p_effects.update(cx, |this, cx| {
                                    this.effects_expanded = !this.effects_expanded;
                                    cx.notify();
                                });
                            },
                            cx,
                            Some(effects_list),
                        );

                        props_items.push(transform_card.into_any_element());
                        props_items.push(switches_card);
                        props_items.push(effects_card);
                        // --- Masks Card (first-class vector masks) ---
                        {
                            let p_masks = panel_entity.clone();
                            let shape_view = self.mask_shape_editors.as_ref().map(|e| MaskShapeView {
                                target: e.target.clone(),
                                kind: e.kind,
                                x: e.x.clone(),
                                y: e.y.clone(),
                                w: e.w.clone(),
                                h: e.h.clone(),
                            });
                            let rename_view = self.mask_rename_editor.as_ref().map(|e| MaskRenameView {
                                target: e.target.clone(),
                                editor: e.editor.clone(),
                            });
                            let masks_list = render_masks_section(
                                &self.state,
                                layer,
                                &panel_entity,
                                &self.combobox_states,
                                shape_view,
                                rename_view,
                                self.trace_open,
                                &self.trace_opts,
                                self.trace_error.clone(),
                                self.shape_clipboard.clone(),
                                cx,
                            );
                            let masks_card = prop_section(
                                "masks",
                                format!("Masks ({})", layer.masks.len()),
                                IconName::Scissors,
                                self.masks_expanded,
                                move |cx| {
                                    p_masks.update(cx, |this, cx| {
                                        this.masks_expanded = !this.masks_expanded;
                                        cx.notify();
                                    });
                                },
                                cx,
                                Some(masks_list),
                            );
                            props_items.push(masks_card);
                        }

                        props_items
                    } else {
                        vec![
                            div()
                                .id("properties_empty_placeholder")
                                .test_support()
                                .p_4()
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .text_center()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(icon_box(IconName::Layers))
                                .child("No layer selected")
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground.opacity(0.7))
                                        .child("Select a layer from the timeline or project panel to inspect its properties.")
                                )
                                .into_any_element(),
                            render_tool_settings(&self.state, window, &panel_entity, cx),
                        ]
                    }),
            );

        if let Some((ref lid, ref path, pos)) = self.context_menu {
            let p_close = cx.entity().clone();
            let p_dismiss_bg = cx.entity().clone();
            let p_dismiss_r = cx.entity().clone();
            let s_menu = self.state.clone();
            let lid_str = lid.clone();
            let path_str = path.clone();

            let mut menu_items = v_flex().gap_0p5().p_1();

            // 1. Reset Value
            let s_rst = s_menu.clone();
            let p_rst = p_close.clone();
            let l_rst = lid_str.clone();
            let pt_rst = path_str.clone();
            menu_items = menu_items.child(
                div()
                    .id("props_ctx_reset_value")
                    .test_support()
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .text_xs()
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        s_rst.update(cx, |s, cx| {
                            s.reset_layer_property(&l_rst, &pt_rst);
                            cx.notify();
                        });
                        p_rst.update(cx, |this, cx| {
                            this.close_context_menu();
                            cx.notify();
                        });
                    })
                    .child("Reset Value"),
            );

            // 2. Modifier Graph...
            let s_mod = s_menu.clone();
            let p_mod = p_close.clone();
            let l_mod = lid_str.clone();
            let pt_mod = effect_path_for_value_key(&path_str);
            menu_items = menu_items.child(
                div()
                    .id("props_ctx_modifier_graph")
                    .test_support()
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .text_xs()
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                        crate::modifier_graph_view::open_modifier_graph_window(
                            s_mod.clone(),
                            l_mod.clone(),
                            pt_mod.clone(),
                            window,
                            cx,
                        );
                        p_mod.update(cx, |this, cx| {
                            this.close_context_menu();
                            cx.notify();
                        });
                    })
                    .child("Modifier Graph..."),
            );

            // 3. Copy Link
            let s_cp = s_menu.clone();
            let p_cp = p_close.clone();
            let l_cp = lid_str.clone();
            let pt_cp = path_str.clone();
            menu_items = menu_items.child(
                div()
                    .id("props_ctx_copy_link")
                    .test_support()
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .text_xs()
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        s_cp.update(cx, |s, cx| {
                            s.copy_property_link(&l_cp, &pt_cp);
                            cx.notify();
                        });
                        p_cp.update(cx, |this, cx| {
                            this.close_context_menu();
                            cx.notify();
                        });
                    })
                    .child("Copy with Property Links"),
            );

            // 4. Paste as Property Link
            let has_link = s_menu.read(cx).copied_property_link.is_some();
            let s_pst = s_menu.clone();
            let p_pst = p_close.clone();
            let l_pst = lid_str.clone();
            let pt_pst = path_str.clone();
            let mut pst_item = div()
                .id("props_ctx_paste_link")
                .test_support()
                .px_2()
                .py_1()
                .rounded_sm()
                .text_xs();
            if has_link {
                pst_item = pst_item
                    .cursor_pointer()
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        s_pst.update(cx, |s, cx| {
                            let _ = s.paste_property_link(&l_pst, &pt_pst);
                            cx.notify();
                        });
                        p_pst.update(cx, |this, cx| {
                            this.close_context_menu();
                            cx.notify();
                        });
                    });
            } else {
                pst_item = pst_item
                    .text_color(cx.theme().muted_foreground)
                    .cursor_not_allowed();
            }
            menu_items = menu_items.child(pst_item.child("Paste as Property Link"));

            // 5. Remove Property Link (if linked)
            if s_menu
                .read(cx)
                .is_layer_property_linked(&lid_str, &path_str)
            {
                let s_rm = s_menu.clone();
                let p_rm = p_close.clone();
                let l_rm = lid_str.clone();
                let pt_rm = path_str.clone();
                menu_items = menu_items.child(
                    div()
                        .id("props_ctx_remove_link")
                        .test_support()
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .text_xs()
                        .text_color(ae::danger())
                        .hover(|s| s.bg(cx.theme().accent))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_rm.update(cx, |s, cx| {
                                s.remove_property_link(&l_rm, &pt_rm);
                                cx.notify();
                            });
                            p_rm.update(cx, |this, cx| {
                                this.close_context_menu();
                                cx.notify();
                            });
                        })
                        .child("Remove Property Link"),
                );
            }

            // 5b. Remove Modifier Graph (if modifier present)
            let pt_mod_check = effect_path_for_value_key(&path_str);
            if s_menu
                .read(cx)
                .get_layer_modifier_graph(&lid_str, &pt_mod_check)
                .is_some()
            {
                let s_rm_mg = s_menu.clone();
                let p_rm_mg = p_close.clone();
                let l_rm_mg = lid_str.clone();
                let pt_rm_mg = pt_mod_check.clone();
                menu_items = menu_items.child(
                    div()
                        .id("props_ctx_remove_modifier_graph")
                        .test_support()
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .text_xs()
                        .text_color(ae::haze())
                        .hover(|s| s.bg(cx.theme().accent))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_rm_mg.update(cx, |s, cx| {
                                s.remove_layer_modifier_graph(&l_rm_mg, &pt_rm_mg);
                                cx.notify();
                            });
                            p_rm_mg.update(cx, |this, cx| {
                                this.close_context_menu();
                                cx.notify();
                            });
                        })
                        .child("Remove Modifier Graph"),
                );
            }

            let p_cancel = p_close.clone();
            menu_items = menu_items.child(
                div()
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .hover(|s| s.bg(cx.theme().muted))
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        p_cancel.update(cx, |this, cx| {
                            this.close_context_menu();
                            cx.notify();
                        });
                    })
                    .child("Cancel"),
            );

            let menu_w = px(170.0);
            let left_pos = pos.x.max(px(0.0));
            let top_pos = pos.y.max(px(0.0));

            root = root
                .child(deferred(
                    Positioner::corner(Anchor::TopLeft, point(px(0.), px(0.)))
                        .margin(px(0.))
                        .child(
                            div()
                                .id("props_context_menu_backdrop")
                                .test_support()
                                .size_full()
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    p_dismiss_bg.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .on_mouse_down(MouseButton::Right, move |_event, _window, cx| {
                                    p_dismiss_r.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                }),
                        ),
                ))
                .child(deferred(
                    Positioner::corner(Anchor::TopLeft, point(left_pos, top_pos))
                        .margin(px(0.))
                        .occlude()
                        .child(
                            div()
                                .w(menu_w)
                                .bg(cx.theme().popover)
                                .border_1()
                                .border_color(cx.theme().border)
                                .rounded_md()
                                .shadow_lg()
                                .text_color(cx.theme().foreground)
                                .child(menu_items),
                        ),
                ));
        }

        root
    }
}

impl BasePanel for PropertiesPanel {
    fn panel_name(&self) -> &'static str {
        "properties"
    }
}

impl Panel for PropertiesPanel {
    fn tab_name(&self, _cx: &App) -> Option<SharedString> {
        Some("Properties".into())
    }

    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        "Properties"
    }
}
