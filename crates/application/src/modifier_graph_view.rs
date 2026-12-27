use std::collections::{HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex, IndexPath, Positioner, StyledExt, TestSupportExt};
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::dock::{BasePanel, DockPlacement, Panel, PanelEvent, PanelId};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use project::modifier::{
    eval_float_curve, ConstantMode, GraphBlendMode, MathOp, ModifierGraph, ModifierNode, NodeKind,
    WaveType,
};
use project::ofx::{ofx_lookup, OfxCategory};
use project::StockPlugin;

use crate::panels::ae;
use crate::state::EditorState;

/// Default pixel height of the top header area (Row 1: 42px + Row 2: 34px + border: 1px = 77px).
/// Only the boot default — the real canvas origin is measured at paint time
/// (the toolbar row can wrap, growing the header).
pub const HEADER_HEIGHT: f32 = 77.0;

/// Sidebar palette section row: (category, [(button label, kind ctor)]).
type PaletteEntry = (&'static str, &'static [(&'static str, fn() -> NodeKind)]);

/// Bounded scalar widget: draggable fill bar + unit readout.
#[derive(Clone, Copy)]
struct ParamRange {
    min: f32,
    max: f32,
    unit: &'static str,
    decimals: u8,
}

impl ParamRange {
    /// Map an OFX descriptor param to its widget: percentages read `%`,
    /// angle params `°`, wide ranges show whole numbers.
    fn ofx(p: &project::ofx::OfxParamDescriptor) -> Self {
        let unit = if p.name.contains("angle") || (p.min <= 0.0 && p.max == 360.0) {
            "°"
        } else if p.min >= 0.0 && p.max == 100.0 {
            "%"
        } else {
            ""
        };
        Self {
            min: p.min,
            max: p.max,
            unit,
            decimals: if p.max - p.min <= 10.0 { 2 } else { 0 },
        }
    }

    fn text(self, value: f32) -> String {
        match self.decimals {
            0 => format!("{value:.0}{}", self.unit),
            _ => format!("{value:.2}{}", self.unit),
        }
    }

    fn fill(self, value: f32) -> f32 {
        ((value - self.min) / (self.max - self.min).max(1e-6)).clamp(0.0, 1.0)
    }
}

/// Widget model for one input socket's stored value.
#[derive(Clone, Copy)]
struct SocketParam {
    key: &'static str,
    value: f32,
    /// `Some` for bounded params (slider); `None` keeps the plain pill.
    range: Option<ParamRange>,
}

/// Display label for a socket: Blend's `a`/`b` read as background/foreground
/// (wire names stay a/b/weight so old saved graphs load untouched).
fn socket_display_label(kind: Option<&NodeKind>, socket: &str) -> String {
    match kind {
        Some(NodeKind::Blend { .. }) => match socket {
            "a" => "Background".to_string(),
            "b" => "Foreground".to_string(),
            _ => titleize_socket(socket),
        },
        // StockOp param sockets show the OFX label of the slot they drive.
        Some(NodeKind::StockOp { plugin, .. }) => socket
            .strip_prefix('p')
            .and_then(|i| i.parse::<usize>().ok())
            .and_then(|i| plugin.descriptor().params.get(i))
            .map_or_else(|| titleize_socket(socket), |p| p.label.to_string()),
        Some(NodeKind::Transform { .. }) => match socket {
            "x" => "Position X".to_string(),
            "y" => "Position Y".to_string(),
            _ => titleize_socket(socket),
        },
        Some(NodeKind::Tile { .. }) => match socket {
            "repeat_x" => "Tiles X".to_string(),
            "repeat_y" => "Tiles Y".to_string(),
            _ => titleize_socket(socket),
        },
        _ => titleize_socket(socket),
    }
}

/// `in_min` → "In Min", `edge0` → "Edge0": socket names are identifiers,
/// the card wants words.
fn titleize_socket(socket: &str) -> String {
    let mut out = String::new();
    for (i, word) in socket.split('_').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

/// Value flavour a socket or wire carries; drives the colour language.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SocketValueType {
    Scalar,
    Vec2,
    Vec3,
    Color,
    /// Spatial transform bus (Transform / Tile / Glow / Bloom).
    Transform,
    Dynamic,
}

impl SocketValueType {
    fn color(self) -> Rgba {
        match self {
            Self::Scalar => ae::graph_socket_float(),
            Self::Vec2 => ae::graph_socket_vec2(),
            Self::Vec3 => ae::graph_socket_vec3(),
            Self::Color => ae::graph_socket_color(),
            Self::Transform => ae::graph_socket_transform(),
            Self::Dynamic => ae::graph_muted(),
        }
    }
}

/// Value an output socket carries (and therefore every wire leaving it).
fn socket_value_type(kind: Option<&NodeKind>, _socket: &str) -> SocketValueType {
    match kind {
        Some(NodeKind::Constant { mode, .. }) => match mode {
            ConstantMode::Vec2 => SocketValueType::Vec2,
            ConstantMode::Vec3 => SocketValueType::Vec3,
            ConstantMode::Color => SocketValueType::Color,
            ConstantMode::Float | ConstantMode::Int => SocketValueType::Scalar,
        },
        Some(NodeKind::MakeVector { dims: 3 }) => SocketValueType::Vec3,
        Some(NodeKind::MakeVector { .. }) => SocketValueType::Vec2,
        Some(NodeKind::MakeColor) => SocketValueType::Color,
        // Break outputs are per-channel scalars (x/y/z, r/g/b/a).
        Some(NodeKind::BreakVector { .. }) | Some(NodeKind::BreakColor) => SocketValueType::Scalar,
        // Colour bus: per-pixel effects and shader nodes.
        Some(NodeKind::StockOp { .. }) | Some(NodeKind::Wgsl { .. }) => SocketValueType::Color,
        // Spatial nodes get their own transform-bus colour.
        Some(NodeKind::Transform { .. })
        | Some(NodeKind::Tile { .. })
        | Some(NodeKind::Glow { .. })
        | Some(NodeKind::Bloom { .. }) => SocketValueType::Transform,
        // Base content and blends inherit whatever the binding asks for.
        Some(NodeKind::BaseValueIn)
        | Some(NodeKind::Blend { .. })
        | Some(NodeKind::Output)
        | None => SocketValueType::Dynamic,
        Some(_) => SocketValueType::Scalar,
    }
}

/// Type an unconnected input expects (drives the socket ring colour).
fn input_socket_type(kind: Option<&NodeKind>, socket: &str) -> SocketValueType {
    match kind {
        // Parameter sockets on scalar nodes take floats.
        Some(
            NodeKind::Math { .. }
            | NodeKind::Lerp { .. }
            | NodeKind::Clamp { .. }
            | NodeKind::Remap { .. }
            | NodeKind::Smoothstep { .. }
            | NodeKind::FloatCurve { .. }
            | NodeKind::Noise { .. }
            | NodeKind::Wave { .. }
            | NodeKind::Stepped { .. }
            | NodeKind::MakeVector { .. }
            | NodeKind::MakeColor,
        ) => SocketValueType::Scalar,
        Some(NodeKind::BreakVector { dims: 3 }) => SocketValueType::Vec3,
        Some(NodeKind::BreakVector { .. }) => SocketValueType::Vec2,
        Some(NodeKind::BreakColor) => SocketValueType::Color,
        Some(NodeKind::StockOp { .. }) => {
            if socket == "in" {
                SocketValueType::Color
            } else {
                SocketValueType::Scalar
            }
        }
        Some(NodeKind::Wgsl { .. }) => {
            if socket == "color" {
                SocketValueType::Color
            } else {
                SocketValueType::Scalar
            }
        }
        Some(NodeKind::Transform { .. }) => {
            if socket == "color" {
                SocketValueType::Transform
            } else {
                SocketValueType::Scalar
            }
        }
        Some(NodeKind::Tile { .. }) => SocketValueType::Scalar,
        Some(NodeKind::Glow { .. } | NodeKind::Bloom { .. }) => {
            if socket == "color" {
                SocketValueType::Transform
            } else {
                SocketValueType::Scalar
            }
        }
        Some(NodeKind::Blend { .. }) => {
            if socket == "weight" {
                SocketValueType::Scalar
            } else {
                SocketValueType::Dynamic
            }
        }
        _ => SocketValueType::Dynamic,
    }
}

/// Map window-space cursor coordinates to header-relative coordinates
/// (no pan, no measured header growth). Kept for delta-only reads.
#[inline]
pub fn event_to_canvas_pos(pos: Point<Pixels>) -> (f32, f32) {
    (pos.x / px(1.0), (pos.y / px(1.0)) - HEADER_HEIGHT)
}

/// Show the node graph for a property on a layer, docked in the workspace.
///
/// One retargetable panel serves every property: if it is already docked (in
/// any region, including the Timeline's bottom dock) it is retargeted and
/// selected there; otherwise it is added to the bottom dock. Panels are
/// created lazily and owned by the dock, so closing the tab drops the view.
pub fn open_modifier_graph_window(
    editor_state: Entity<EditorState>,
    layer_id: String,
    prop_path: String,
    window: &mut Window,
    cx: &mut App,
) {
    let (Some(dock), existing) = (
        editor_state
            .read(cx)
            .dock_area()
            .and_then(|weak| weak.upgrade()),
        editor_state.read(cx).graph_view(),
    ) else {
        return;
    };

    let view = match existing.and_then(|weak| weak.upgrade()) {
        Some(view) => {
            view.update(cx, |view, cx| view.set_target(&layer_id, &prop_path, cx));
            view
        }
        None => {
            let view = cx.new(|cx| {
                ModifierGraphView::new(
                    editor_state.clone(),
                    layer_id.clone(),
                    prop_path.clone(),
                    window,
                    cx,
                )
            });
            editor_state.update(cx, |state, _| state.set_graph_view(&view));
            view
        }
    };

    let id = PanelId::from(view.entity_id());
    let docked = [
        DockPlacement::Left,
        DockPlacement::Center,
        DockPlacement::Right,
        DockPlacement::Bottom,
    ]
    .into_iter()
    .find(|placement| {
        dock.read(cx)
            .layout(*placement)
            .and_then(|tree| tree.find_panel_node(id))
            .is_some()
    });
    dock.update(cx, |dock, cx| {
        if docked.is_none() {
            dock.add_panel(
                view.clone(),
                DockPlacement::Bottom,
                Some(px(320.)),
                window,
                cx,
            );
        }
        dock.select_panel(id, window, cx);
    });
}

/// Active wire connection drag state.
#[derive(Clone, Debug)]
pub struct WireDragState {
    /// True if drag started from an Input socket seeking an Output socket;
    /// false if started from an Output socket seeking an Input socket.
    pub is_from_input: bool,
    pub node_id: String,
    pub socket_name: String,
    /// Current canvas-space cursor position
    pub cur_x: f32,
    pub cur_y: f32,
    /// Initial canvas-space click position to distinguish stationary click vs drag
    pub start_x: f32,
    pub start_y: f32,
}

/// Standalone interactive visual node graph editor for modifier graphs.
pub struct ModifierGraphView {
    focus_handle: FocusHandle,
    editor_state: Entity<EditorState>,
    layer_id: String,
    prop_path: String,
    pub graph: ModifierGraph,
    /// True when editing an inline effect graph (effect:"graph:" paths):
    /// renames the Content node and applies effect-specific chrome.
    is_effect_graph: bool,
    _subscription: Subscription,
    /// Dragging a node: `(node_id, initial_canvas_x, initial_canvas_y, initial_node_x, initial_node_y)`
    dragging_node: Option<(String, f32, f32, f32, f32)>,
    /// Connecting a wire state
    pub connecting_wire: Option<WireDragState>,
    /// Selected node ID
    selected_node: Option<String>,
    /// Canvas pan offset (X, Y)
    pub(crate) pan_offset: (f32, f32),
    /// Window-space origin of the canvas, measured at paint time. Cursors
    /// map through this instead of a hardcoded header height.
    canvas_origin: std::sync::Arc<std::sync::Mutex<(f32, f32)>>,
    /// Canvas panning: `(initial_canvas_x, initial_canvas_y, initial_pan_x, initial_pan_y)`
    pub(crate) panning_canvas: Option<(f32, f32, f32, f32)>,
    /// Scrubbing param: `(node_id, param_name, last_mouse_x, original_val)`
    scrubbing_param: Option<(String, String, f32, f32)>,
    /// True once the active param scrub moved (a press without movement
    /// opens keyboard entry instead, like timeline value pills).
    scrub_moved: bool,
    /// Param currently under keyboard entry: `(node_id, param_name)`.
    pub(crate) editing_param: Option<(String, String)>,
    /// Retained single-line editor for `editing_param`.
    pub(crate) param_editor: Option<Entity<InputState>>,
    /// Subscription for the retained editor.
    param_editor_sub: Option<Subscription>,
    /// Retained Blend-mode Combobox states, keyed by blend node id.
    blend_combos: HashMap<String, Entity<ComboboxState<SearchableVec<String>>>>,
    /// Confirm subscriptions for the retained blend Comboboxes.
    blend_combo_subs: HashMap<String, Subscription>,
    /// Retained Math-op Combobox states, keyed by math node id.
    math_combos: HashMap<String, Entity<ComboboxState<SearchableVec<String>>>>,
    /// Confirm subscriptions for the retained math Comboboxes.
    math_combo_subs: HashMap<String, Subscription>,
    /// Node palette sidebar section open/closed (Value/Color/Space/Bus/Driver).
    /// Sections start collapsed: the sidebar is a clean list of categories.
    palette_open: [bool; 5],
    /// Effects sidebar section (dynamic, from the stock plugin registry).
    effects_open: bool,
    /// Node palette search query (filters sections and effect nodes live).
    pub palette_search: String,
    /// Right-click canvas menu node search query.
    pub menu_search: String,
    /// Constant node whose color widget channels are expanded.
    expanded_color: Option<String>,
    /// Curve widget drag: `(node_id, zone index, start_y, start_lift)`.
    curve_scrub: Option<(String, usize, f32, f32)>,
    /// Float Curve point drag: (node_id, point index, start mouse x/y,
    /// start point coordinates).
    float_curve_drag: Option<(String, usize, f32, f32, [f32; 2])>,
    /// Float Curve readout/remove selection, per node id.
    float_curve_selected: HashMap<String, usize>,
    /// Float Curve plot zoom per node id (1.0 = full 0..1 range).
    float_curve_zoom: HashMap<String, f32>,
    /// Right-click context menu (a node card, or the empty canvas).
    context_menu: Option<GraphNodeMenu>,
}

/// Action behind a context-menu row.
type MenuAction = Box<dyn Fn(&mut ModifierGraphView, &mut Context<ModifierGraphView>)>;

/// Right-click context menu state for the graph canvas.
#[derive(Clone)]
pub(crate) struct GraphNodeMenu {
    /// Node the menu acts on; `None` for the empty-canvas menu.
    pub node_id: Option<String>,
    /// Window-space anchor (the click position).
    pub pos: Point<Pixels>,
}

impl ModifierGraphView {
    pub fn new(
        editor_state: Entity<EditorState>,
        layer_id: String,
        prop_path: String,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let is_effect_graph = prop_path.starts_with("graph:");
        let graph = editor_state.update(cx, |s, _cx| {
            s.ensure_layer_modifier_graph(&layer_id, &prop_path)
        });

        let sub = cx.observe(&editor_state, |this, state, cx| {
            this.refresh_graph_from_state(state.read(cx));
            cx.notify();
        });

        Self {
            focus_handle,
            editor_state,
            layer_id,
            prop_path,
            graph,
            is_effect_graph,
            _subscription: sub,
            dragging_node: None,
            connecting_wire: None,
            selected_node: None,
            pan_offset: (0.0, 0.0),
            canvas_origin: std::sync::Arc::new(std::sync::Mutex::new((0.0, HEADER_HEIGHT))),
            panning_canvas: None,
            scrubbing_param: None,
            scrub_moved: false,
            editing_param: None,
            param_editor: None,
            param_editor_sub: None,
            blend_combos: HashMap::new(),
            blend_combo_subs: HashMap::new(),
            math_combos: HashMap::new(),
            math_combo_subs: HashMap::new(),
            palette_open: [false; 5],
            effects_open: false,
            palette_search: String::new(),
            menu_search: String::new(),
            expanded_color: None,
            curve_scrub: None,
            float_curve_drag: None,
            float_curve_selected: HashMap::new(),
            float_curve_zoom: HashMap::new(),
            context_menu: None,
        }
    }

    /// Point this panel at another property's graph.
    pub fn set_target(&mut self, layer_id: &str, prop_path: &str, cx: &mut Context<Self>) {
        self.layer_id = layer_id.to_string();
        self.prop_path = prop_path.to_string();
        self.is_effect_graph = prop_path.starts_with("graph:");
        self.graph = self.editor_state.update(cx, |s, _| {
            s.ensure_layer_modifier_graph(layer_id, prop_path)
        });
        // Per-target editor state cannot survive the swap: node ids, wires
        // and the in-flight param editor all belong to the old graph.
        self.selected_node = None;
        self.connecting_wire = None;
        self.editing_param = None;
        self.param_editor = None;
        self.param_editor_sub = None;
        self.blend_combos.clear();
        self.blend_combo_subs.clear();
        self.math_combos.clear();
        self.math_combo_subs.clear();
        self.pan_offset = (0.0, 0.0);
        self.scrubbing_param = None;
        self.expanded_color = None;
        self.curve_scrub = None;
        self.float_curve_drag = None;
        self.float_curve_selected.clear();
        self.float_curve_zoom.clear();
        self.context_menu = None;
        cx.notify();
    }

    /// Property this panel is currently showing.
    pub fn target(&self) -> (&str, &str) {
        (&self.layer_id, &self.prop_path)
    }

    /// Window-space cursor → canvas space (pre-pan). Use for drag deltas only.
    fn cursor_canvas(&self, pos: Point<Pixels>) -> (f32, f32) {
        let (ox, oy) = *self.canvas_origin.lock().unwrap();
        (pos.x / px(1.0) - ox, pos.y / px(1.0) - oy)
    }

    /// Window-space cursor → panned canvas space (the space cards, wires and
    /// sockets are drawn and snap-tested in). Use for all absolute positions.
    fn cursor_canvas_abs(&self, pos: Point<Pixels>) -> (f32, f32) {
        let (x, y) = self.cursor_canvas(pos);
        (x + self.pan_offset.0, y + self.pan_offset.1)
    }

    /// Reload the displayed graph when editor state changed underneath us
    /// (undo/redo, Remove Modifier Graph). No-op while a node/scrub/wire
    /// gesture is in flight, since local (unsynced) positions would be
    /// clobbered; the next state change after the gesture reloads.
    fn refresh_graph_from_state(&mut self, s: &EditorState) {
        if self.dragging_node.is_some()
            || self.scrubbing_param.is_some()
            || self.connecting_wire.is_some()
            || self.editing_param.is_some()
        {
            return;
        }
        let external = match s.get_layer_modifier_graph(&self.layer_id, &self.prop_path) {
            Some(g) => g,
            None => {
                // Missing graph + existing target = removed externally.
                // Missing target (e.g. effect graph whose effect is not
                // in state yet) means the local copy is the working one.
                let exists = match s
                    .active_composition()
                    .and_then(|c| c.get_layer(&self.layer_id))
                {
                    Some(layer) => match self.prop_path.strip_prefix("graph:") {
                        Some(fx_id) => layer.effects.iter().any(|e| e.id == fx_id),
                        None => true,
                    },
                    None => false,
                };
                if !exists {
                    return;
                }
                project::ModifierGraph::default_passthrough()
            }
        };
        if external == self.graph {
            return;
        }
        self.graph = external;
        if self
            .selected_node
            .as_deref()
            .is_some_and(|id| self.graph.get_node(id).is_none())
        {
            self.selected_node = None;
        }
        self.blend_combos.clear();
        self.blend_combo_subs.clear();
        self.math_combos.clear();
        self.math_combo_subs.clear();
    }

    /// Take the single undo checkpoint for a scrub gesture; moves during
    /// the gesture sync without checkpointing (apply_param_scrub).
    fn begin_graph_edit(&self, cx: &mut Context<Self>) {
        self.editor_state.update(cx, |s, cx| {
            s.checkpoint();
            cx.notify();
        });
    }

    /// Sync the current graph back into EditorState so changes immediately evaluate in the compositor.
    fn sync_to_state(&self, cx: &mut Context<Self>) {
        self.sync_to_state_inner(cx, true);
    }

    fn sync_to_state_inner(&self, cx: &mut Context<Self>, checkpoint: bool) {
        let lid = self.layer_id.clone();
        let path = self.prop_path.clone();
        let g = self.graph.clone();
        self.editor_state.update(cx, |s, cx| {
            if checkpoint && s.get_layer_modifier_graph(&lid, &path).as_ref() != Some(&g) {
                s.checkpoint();
            }
            s.set_layer_modifier_graph(&lid, &path, g);
            cx.notify();
        });
        cx.notify();
    }

    /// Ensure a retained Math-op Combobox exists per live math node
    /// (created on first render; dropped when the node is deleted).
    fn ensure_math_combos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live: HashSet<String> = self
            .graph
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, NodeKind::Math { .. }))
            .map(|n| n.id.clone())
            .collect();
        self.math_combos.retain(|k, _| live.contains(k));
        self.math_combo_subs.retain(|k, _| live.contains(k));
        for id in &live {
            if self.math_combos.contains_key(id) {
                continue;
            }
            let labels: Vec<String> = MathOp::ALL.iter().map(|m| m.label().to_string()).collect();
            let idx = self
                .graph
                .get_node(id)
                .and_then(|n| match n.kind {
                    NodeKind::Math { op, .. } => Some(op.index()),
                    _ => None,
                })
                .unwrap_or(0);
            let st = cx.new(|cx| {
                ComboboxState::new(
                    SearchableVec::new(labels),
                    vec![IndexPath::new(idx)],
                    window,
                    cx,
                )
            });
            let view = cx.entity().clone();
            let nid = id.clone();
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
                    let Some(op) = MathOp::from_label(v) else {
                        return;
                    };
                    // Deferred: the menu click/Enter fires while this view
                    // is mid-update (event dispatch runs inside it).
                    let view = view.clone();
                    let nid = nid.clone();
                    cx.defer(move |cx| {
                        view.update(cx, |this, cx| {
                            if let Some(n) = this.graph.get_node_mut(&nid) {
                                if let NodeKind::Math { op: o, .. } = &mut n.kind {
                                    *o = op;
                                    this.sync_to_state(cx);
                                }
                            }
                        });
                    });
                },
            );
            self.math_combos.insert(id.clone(), st);
            self.math_combo_subs.insert(id.clone(), sub);
        }
    }

    /// Ensure a retained Blend-mode Combobox exists per live blend node
    /// (created on first render; dropped when the node is deleted).
    fn ensure_blend_combos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live: HashSet<String> = self
            .graph
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, NodeKind::Blend { .. }))
            .map(|n| n.id.clone())
            .collect();
        self.blend_combos.retain(|k, _| live.contains(k));
        self.blend_combo_subs.retain(|k, _| live.contains(k));
        for id in &live {
            if self.blend_combos.contains_key(id) {
                continue;
            }
            let labels: Vec<String> = GraphBlendMode::ALL
                .iter()
                .map(|m| m.label().to_string())
                .collect();
            let idx = self
                .graph
                .get_node(id)
                .and_then(|n| match n.kind {
                    NodeKind::Blend { mode, .. } => Some(mode.index()),
                    _ => None,
                })
                .unwrap_or(0);
            let st = cx.new(|cx| {
                ComboboxState::new(
                    SearchableVec::new(labels),
                    vec![IndexPath::new(idx)],
                    window,
                    cx,
                )
            });
            let view = cx.entity().clone();
            let nid = id.clone();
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
                    let Some(mode) = GraphBlendMode::from_label(v) else {
                        return;
                    };
                    // Deferred: the menu click/Enter fires while this view
                    // is mid-update (event dispatch runs inside it).
                    let view = view.clone();
                    let nid = nid.clone();
                    cx.defer(move |cx| {
                        view.update(cx, |this, cx| {
                            if let Some(n) = this.graph.get_node_mut(&nid) {
                                if let NodeKind::Blend { mode: m, .. } = &mut n.kind {
                                    *m = mode;
                                    this.sync_to_state(cx);
                                }
                            }
                        });
                    });
                },
            );
            self.blend_combos.insert(id.clone(), st);
            self.blend_combo_subs.insert(id.clone(), sub);
        }
    }

    /// Add a new node of the given kind at a convenient position.
    /// Color-bus effects are spliced into the live chain (previous source →
    /// new node → Output) so adding one changes the image immediately
    /// instead of landing as an unconnected card.
    pub fn add_node(&mut self, kind: NodeKind, cx: &mut Context<Self>) {
        // Position staggered in canvas view
        let offset_x = 220.0 + ((self.graph.nodes.len() as f32 % 5.0) * 40.0) - self.pan_offset.0;
        let offset_y = 120.0 + ((self.graph.nodes.len() as f32 % 5.0) * 35.0) - self.pan_offset.1;
        self.add_node_at(kind, offset_x, offset_y, cx);
    }

    /// Add a node at an explicit panned canvas position.
    pub fn add_node_at(&mut self, kind: NodeKind, pos_x: f32, pos_y: f32, cx: &mut Context<Self>) {
        let splice_in = match kind {
            NodeKind::StockOp { .. } => Some("in"),
            NodeKind::Blend { .. } => Some("a"),
            NodeKind::Wgsl { .. }
            | NodeKind::Glow { .. }
            | NodeKind::Bloom { .. }
            | NodeKind::Transform { .. } => Some("color"),
            _ => None,
        };
        let base = kind.title().to_lowercase().replace(' ', "_");
        let mut count = self.graph.nodes.len() + 1;
        let id = loop {
            let candidate = format!("node_{base}_{count}");
            if self.graph.get_node(&candidate).is_none() {
                break candidate;
            }
            count += 1;
        };

        let node = ModifierNode::new(id.clone(), pos_x, pos_y, kind);
        self.graph.add_node(node);

        if let Some(in_socket) = splice_in {
            if let Some(out_id) = self
                .graph
                .nodes
                .iter()
                .find(|n| matches!(n.kind, NodeKind::Output))
                .map(|n| n.id.clone())
            {
                let prev = self
                    .graph
                    .connections
                    .iter()
                    .find(|c| c.to_node == out_id && c.to_socket == "result")
                    .map(|c| (c.from_node.clone(), c.from_socket.clone()));
                if let Some((from_node, from_socket)) = prev {
                    self.graph
                        .connect(from_node, from_socket, id.clone(), in_socket);
                }
                self.graph.connect(id, "value", out_id, "result");
            }
        }
        self.sync_to_state(cx);
    }

    /// Paste copied property link as a new DriverLink node into the graph.
    /// Can be called multiple times, creating multiple driver link nodes!
    pub fn paste_copied_property_link(&mut self, cx: &mut Context<Self>) {
        let copied = self.editor_state.read(cx).copied_property_link.clone();
        if let Some((driver_layer_id, driver_prop_path)) = copied {
            self.add_node(
                NodeKind::DriverLink {
                    driver_layer_id,
                    driver_prop_path,
                },
                cx,
            );
        }
    }

    /// Reset graph to default passthrough.
    pub fn reset_graph(&mut self, cx: &mut Context<Self>) {
        self.graph = ModifierGraph::default_passthrough();
        self.pan_offset = (0.0, 0.0);
        self.selected_node = None;
        self.connecting_wire = None;
        self.sync_to_state(cx);
    }

    /// Connect sockets.
    pub fn connect_sockets(
        &mut self,
        from_node: &str,
        from_socket: &str,
        to_node: &str,
        to_socket: &str,
        cx: &mut Context<Self>,
    ) {
        self.graph
            .connect(from_node, from_socket, to_node, to_socket);
        self.connecting_wire = None;
        self.sync_to_state(cx);
    }

    /// Disconnect an input socket.
    pub fn disconnect_socket(&mut self, to_node: &str, to_socket: &str, cx: &mut Context<Self>) {
        self.graph.disconnect_input(to_node, to_socket);
        self.sync_to_state(cx);
    }

    /// Disconnect every incoming wire of a node.
    pub fn disconnect_node_inputs(&mut self, node_id: &str, cx: &mut Context<Self>) {
        self.graph.connections.retain(|c| c.to_node != node_id);
        self.sync_to_state(cx);
    }

    /// Remove a node by ID.
    pub fn remove_node(&mut self, node_id: &str, cx: &mut Context<Self>) {
        // Output node cannot be deleted
        if let Some(n) = self.graph.get_node(node_id) {
            if matches!(n.kind, NodeKind::Output) {
                return;
            }
        }
        self.graph.remove_node(node_id);
        if self.selected_node.as_deref() == Some(node_id) {
            self.selected_node = None;
        }
        self.sync_to_state(cx);
    }

    /// Duplicate a node (offset copy, no wires). Output cannot be
    /// duplicated. Returns the new node's id.
    pub fn duplicate_node(&mut self, node_id: &str, cx: &mut Context<Self>) -> Option<String> {
        let src = self.graph.get_node(node_id)?.clone();
        if matches!(src.kind, NodeKind::Output) {
            return None;
        }
        let base = src.kind.title().to_lowercase().replace(' ', "_");
        let mut n = self.graph.nodes.len() + 1;
        let id = loop {
            let candidate = format!("node_{base}_{n}");
            if self.graph.get_node(&candidate).is_none() {
                break candidate;
            }
            n += 1;
        };
        self.graph.add_node(ModifierNode::new(
            id.clone(),
            src.pos_x + 40.0,
            src.pos_y + 40.0,
            src.kind,
        ));
        self.selected_node = Some(id.clone());
        self.sync_to_state(cx);
        Some(id)
    }

    /// Close the node context menu.
    pub fn close_context_menu(&mut self) {
        self.context_menu = None;
    }

    /// Open the node context menu (a node, or `None` for the canvas).
    pub(crate) fn open_context_menu(
        &mut self,
        node_id: Option<String>,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = Some(GraphNodeMenu { node_id, pos });
        if let Some(nid) = self.context_menu.as_ref().and_then(|m| m.node_id.as_ref()) {
            self.selected_node = Some(nid.clone());
        }
        cx.notify();
    }

    /// Attempt to complete a wire connection to a target position.
    /// Returns true if a connection was made.
    pub fn try_finish_wire_connection(
        &mut self,
        target_canvas_x: f32,
        target_canvas_y: f32,
        pan_x: f32,
        pan_y: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        let wire = match &self.connecting_wire {
            Some(w) => w.clone(),
            None => return false,
        };

        let snap_radius = 48.0;
        let mut best_candidate = None;
        let mut best_score = f32::MAX;

        for node in &self.graph.nodes {
            if node.id == wire.node_id {
                continue; // Cannot connect a node to itself
            }
            let (nx, ny) = (node.pos_x + pan_x, node.pos_y + pan_y);
            let inside_node = target_canvas_x >= (nx - 10.0)
                && target_canvas_x <= (nx + 210.0)
                && target_canvas_y >= (ny - 5.0)
                && target_canvas_y <= (ny + 180.0);

            if !wire.is_from_input {
                // Dragging from OUTPUT socket -> seeking an INPUT socket
                // (input rows sit below the output rows).
                let out_len = node.kind.output_sockets().len();
                for (idx, in_name) in node.kind.input_sockets().iter().enumerate() {
                    let sx = nx + 14.0;
                    let sy = ny + 41.0 + ((out_len + idx) as f32 * 26.0);
                    let dx = target_canvas_x - sx;
                    let dy = target_canvas_y - sy;
                    let dist = (dx * dx + dy * dy).sqrt();

                    let score = if inside_node {
                        dist
                    } else if dist <= snap_radius {
                        dist + 200.0
                    } else {
                        f32::MAX
                    };

                    if score < best_score {
                        best_score = score;
                        best_candidate = Some((node.id.clone(), (*in_name).to_string(), false));
                    }
                }
            } else {
                // Dragging from INPUT socket -> seeking an OUTPUT socket
                for (idx, out_name) in node.kind.output_sockets().iter().enumerate() {
                    let sx = nx + 186.0;
                    let sy = ny + 41.0 + (idx as f32 * 26.0);
                    let dx = target_canvas_x - sx;
                    let dy = target_canvas_y - sy;
                    let dist = (dx * dx + dy * dy).sqrt();

                    let score = if inside_node {
                        dist
                    } else if dist <= snap_radius {
                        dist + 200.0
                    } else {
                        f32::MAX
                    };

                    if score < best_score {
                        best_score = score;
                        best_candidate = Some((node.id.clone(), (*out_name).to_string(), true));
                    }
                }
            }
        }

        if let Some((target_node, target_socket, is_target_output)) = best_candidate {
            if is_target_output {
                // Wire was from input socket; target is output socket
                self.connect_sockets(
                    &target_node,
                    &target_socket,
                    &wire.node_id,
                    &wire.socket_name,
                    cx,
                );
            } else {
                // Wire was from output socket; target is input socket
                self.connect_sockets(
                    &wire.node_id,
                    &wire.socket_name,
                    &target_node,
                    &target_socket,
                    cx,
                );
            }
            self.connecting_wire = None;
            return true;
        }

        false
    }
}

impl Focusable for ModifierGraphView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<PanelEvent> for ModifierGraphView {}

impl BasePanel for ModifierGraphView {
    fn panel_name(&self) -> &'static str {
        "modifier_graph"
    }
}

impl Panel for ModifierGraphView {
    fn tab_name(&self, _cx: &App) -> Option<SharedString> {
        Some(
            if self.is_effect_graph {
                "Effect Graph"
            } else {
                "Node Graph"
            }
            .into(),
        )
    }

    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        "Node Graph"
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}

impl Render for ModifierGraphView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_blend_combos(window, cx);
        self.ensure_math_combos(window, cx);
        let (factor, base_val, evaluated_out, is_driven) = {
            let s = self.editor_state.read(cx);
            let factor = s.get_layer_progression_factor(&self.layer_id);
            let is_driven = s.is_layer_property_linked(&self.layer_id, &self.prop_path);
            let base = s.get_layer_property_live_value(&self.layer_id, &self.prop_path);
            let out = self
                .graph
                .evaluate_with_resolver(base, factor, &|lid, prop| {
                    s.get_layer_property_live_value(lid, prop)
                });
            (factor, base, out, is_driven)
        };

        let entity = cx.entity().clone();

        // 1. Top Header & Toolbar
        let header = self.render_header(factor, base_val, evaluated_out, is_driven, &entity, cx);

        // 2. Node palette sidebar + canvas
        let canvas = self.render_canvas(&entity, cx);
        let palette = self.render_node_palette(&entity, window, cx);

        // 3. Right-click context menu (nodes / empty canvas), cursor-anchored
        let ent_key = entity.clone();
        let mut root = v_flex()
            .id("modifier_graph_root")
            .test_support()
            .size_full()
            .bg(cx.theme().background)
            .track_focus(&self.focus_handle)
            .on_key_down(move |event, _window, cx| {
                let mods = event.keystroke.modifiers;
                let ctrl = mods.control || mods.platform;
                let key = event.keystroke.key.to_lowercase();
                if ctrl && key == "v" {
                    ent_key.update(cx, |this, cx| {
                        this.paste_copied_property_link(cx);
                    });
                }
            })
            .child(header)
            .child(
                h_flex()
                    .flex_1()
                    .min_h(px(0.))
                    .items_stretch()
                    .overflow_hidden()
                    .child(palette)
                    .child(div().flex_1().child(canvas)),
            );

        if let Some(menu) = self.context_menu.clone() {
            // Full-window click-catcher that closes the menu.
            let p_dismiss_l = entity.clone();
            let p_dismiss_r = entity.clone();
            root = root.child(deferred(
                Positioner::corner(Anchor::TopLeft, point(px(0.), px(0.)))
                    .margin(px(0.))
                    .child(
                        div()
                            .id("graph_ctx_backdrop")
                            .test_support()
                            .size_full()
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                p_dismiss_l.update(cx, |this, _| this.close_context_menu());
                            })
                            .on_mouse_down(MouseButton::Right, move |_event, _window, cx| {
                                p_dismiss_r.update(cx, |this, _| this.close_context_menu());
                            }),
                    ),
            ));

            let is_output = menu
                .node_id
                .as_deref()
                .and_then(|nid| self.graph.get_node(nid))
                .is_some_and(|n| matches!(n.kind, NodeKind::Output));
            let has_copied_link = self.editor_state.read(cx).copied_property_link.is_some();

            let menu_box = {
                let row_fg = cx.theme().foreground;
                let row_accent = cx.theme().accent;
                let row_accent_fg = cx.theme().accent_foreground;
                let row = |id: SharedString,
                           label: SharedString,
                           entity: Entity<Self>,
                           action: MenuAction| {
                    let ent = entity;
                    div()
                        .id(id)
                        .test_support()
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .text_xs()
                        .text_color(row_fg)
                        .hover(|s| s.bg(row_accent).text_color(row_accent_fg))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            ent.update(cx, |this, cx| {
                                action(this, cx);
                                this.close_context_menu();
                                cx.notify();
                            });
                        })
                        .child(label)
                };
                let header_row = div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(if menu.node_id.is_some() {
                        "Node"
                    } else {
                        "Canvas"
                    });
                let mut box_ = v_flex()
                    .id("graph_ctx_menu")
                    .test_support()
                    .w(px(232.))
                    .max_h(px((window.bounds().size.height / px(1.0) - 16.0).max(120.0)))
                    .overflow_y_scroll()
                    .p_1()
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_md()
                    .shadow_lg()
                    .on_mouse_down_out({
                        let p_dismiss_out = entity.clone();
                        move |_event, _window, cx| {
                            p_dismiss_out.update(cx, |this, _| this.close_context_menu());
                        }
                    })
                    .child(header_row);
                if let Some(nid) = menu.node_id.clone() {
                    if is_output {
                        box_ = box_.child(
                            div()
                                .px_2()
                                .py_1()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Output node is fixed"),
                        );
                    } else {
                        let nid_dup = nid.clone();
                        box_ = box_.child(row(
                            "graph_ctx_duplicate".into(),
                            "Duplicate".into(),
                            entity.clone(),
                            Box::new(move |this, cx| {
                                this.duplicate_node(&nid_dup, cx);
                            }),
                        ));
                        let nid_disc = nid.clone();
                        box_ = box_.child(row(
                            "graph_ctx_disconnect_inputs".into(),
                            "Disconnect Inputs".into(),
                            entity.clone(),
                            Box::new(move |this, cx| {
                                this.disconnect_node_inputs(&nid_disc, cx);
                            }),
                        ));
                        let nid_del = nid.clone();
                        box_ = box_.child(row(
                            "graph_ctx_delete".into(),
                            "Delete".into(),
                            entity.clone(),
                            Box::new(move |this, cx| {
                                this.remove_node(&nid_del, cx);
                            }),
                        ));
                    }
                } else {
                    let ent_search = entity.clone();
                    let search_input =
                        window.use_keyed_state("mg_ctx_search_input", cx, move |window, cx| {
                            let input = cx.new(|cx| {
                                InputState::new(window, cx).placeholder("Search nodes...")
                            });
                            let subscription =
                                cx.subscribe(&input, move |_, input, event: &InputEvent, cx| {
                                    if !matches!(event, InputEvent::Change) {
                                        return;
                                    }
                                    let value = input.read(cx).value().to_string();
                                    ent_search.update(cx, |this, cx| {
                                        this.menu_search = value;
                                        cx.notify();
                                    });
                                });
                            (input, subscription)
                        });
                    box_ = box_.child(
                        div().px_1().py_1().child(
                            div()
                                .id("graph_ctx_search")
                                .test_support()
                                .child(Input::new(&search_input.read(cx).0)),
                        ),
                    );
                    let query = self.menu_search.trim().to_lowercase();
                    let searching = !query.is_empty();
                    if searching {
                        let matches = |label: &str| label.to_lowercase().contains(&query);
                        let menu_pos = menu.pos;
                        let mut found = 0usize;
                        for (cat, btns) in Self::PALETTE_SECTIONS.iter() {
                            let cat_match = matches(cat);
                            for (label, ctor) in btns.iter() {
                                if !cat_match && !matches(label) {
                                    continue;
                                }
                                found += 1;
                                let ctor = *ctor;
                                let id = SharedString::from(format!(
                                    "graph_ctx_add_{}",
                                    label.to_lowercase().replace(' ', "_")
                                ));
                                box_ = box_.child(row(
                                    id,
                                    SharedString::from(*label),
                                    entity.clone(),
                                    Box::new(move |this, cx| {
                                        let (rx, ry) = this.cursor_canvas(menu_pos);
                                        this.add_node_at(
                                            ctor(),
                                            rx - this.pan_offset.0,
                                            ry - this.pan_offset.1,
                                            cx,
                                        );
                                    }),
                                ));
                            }
                        }
                        if matches("driver") || matches("driver link") {
                            found += 1;
                            box_ = box_.child(row(
                                "graph_ctx_add_driver_link".into(),
                                "Driver Link".into(),
                                entity.clone(),
                                Box::new(|this, cx| this.add_driver_node(cx)),
                            ));
                        }
                        if self.is_effect_graph {
                            for plugin in StockPlugin::all().iter().filter(|p| p.graph_capable()) {
                                let Some(desc) = ofx_lookup(plugin.plugin_id()) else {
                                    continue;
                                };
                                if !(matches(desc.label)
                                    || matches(desc.category.label())
                                    || matches(plugin.plugin_id()))
                                {
                                    continue;
                                }
                                found += 1;
                                let plugin = *plugin;
                                let params: Vec<f32> =
                                    desc.params.iter().map(|p| p.default).collect();
                                let id = SharedString::from(format!(
                                    "graph_ctx_add_fx_{}",
                                    plugin.plugin_id().to_lowercase().replace(['.', ' '], "_")
                                ));
                                box_ = box_.child(row(
                                    id,
                                    SharedString::from(desc.label),
                                    entity.clone(),
                                    Box::new(move |this, cx| {
                                        let (rx, ry) = this.cursor_canvas(menu_pos);
                                        this.add_node_at(
                                            NodeKind::StockOp {
                                                plugin,
                                                params: params.clone(),
                                            },
                                            rx - this.pan_offset.0,
                                            ry - this.pan_offset.1,
                                            cx,
                                        );
                                    }),
                                ));
                            }
                        }
                        if found == 0 {
                            box_ = box_.child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("No matching nodes"),
                            );
                        }
                    }
                    if has_copied_link {
                        box_ = box_.child(row(
                            "graph_ctx_paste_driver_link".into(),
                            "Paste Driver Link".into(),
                            entity.clone(),
                            Box::new(|this, cx| {
                                this.paste_copied_property_link(cx);
                            }),
                        ));
                    }
                    box_ = box_.child(row(
                        "graph_ctx_reset_view".into(),
                        "Reset View".into(),
                        entity.clone(),
                        Box::new(|this, _cx| {
                            this.pan_offset = (0.0, 0.0);
                        }),
                    ));
                }
                box_
            };
            root = root.child(deferred(
                Positioner::corner(Anchor::TopLeft, menu.pos)
                    .margin(px(8.))
                    .occlude()
                    .child(menu_box),
            ));
        }

        root
    }
}

impl ModifierGraphView {
    fn render_header(
        &self,
        factor: f32,
        base_val: f32,
        evaluated_out: f32,
        is_driven: bool,
        entity: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> Div {
        let ent_paste_link = entity.clone();
        let ent_reset = entity.clone();
        let this_copied_link = self.editor_state.read(cx).copied_property_link.clone();

        v_flex()
            .w_full()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().secondary)
            .child(
                // Row 1: Title and Live Readouts
                h_flex()
                    .w_full()
                    .h(px(42.))
                    .px_4()
                    .justify_between()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .w(px(18.))
                                    .h(px(18.))
                                    .items_center()
                                    .justify_center()
                                    .text_color(cx.theme().accent)
                                    .child(IconName::GitFork),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                                    .child(if self.is_effect_graph {
                                        "Effect Node Graph".to_string()
                                    } else {
                                        format!("Modifier Graph: {}", self.prop_path)
                                    }),
                            ),
                    )
                    .child(
                        // Live Readouts (Progression Factor, Base Value, Evaluated Result)
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .px_2p5()
                                    .py_1()
                                    .rounded_md()
                                    .bg(ae::graph_selected_bg())
                                    .border_1()
                                    .border_color(ae::accent())
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(ae::graph_accent_text())
                                            .child("Layer Factor:"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_bold()
                                            .text_color(ae::timecode())
                                            .child(format!("{factor:.3}")),
                                    ),
                            )
                            .child({
                                let mut pill = h_flex()
                                    .gap_1p5()
                                    .px_2p5()
                                    .py_1()
                                    .rounded_md()
                                    .bg(if is_driven {
                                        ae::graph_danger_bg()
                                    } else {
                                        ae::graph_warn_bg()
                                    })
                                    .border_1()
                                    .border_color(if is_driven {
                                        ae::graph_red()
                                    } else {
                                        ae::graph_gold()
                                    });
                                if is_driven {
                                    pill = pill.child(
                                        div()
                                            .w(px(14.))
                                            .h(px(14.))
                                            .items_center()
                                            .justify_center()
                                            .text_color(ae::graph_red())
                                            .child(IconName::Link),
                                    );
                                }
                                pill.child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(if is_driven {
                                            ae::graph_danger_text()
                                        } else {
                                            ae::graph_warn_text()
                                        })
                                        .child(if is_driven {
                                            "Driver Value:"
                                        } else {
                                            "Base Value:"
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_bold()
                                        .text_color(if is_driven {
                                            ae::graph_red()
                                        } else {
                                            ae::graph_gold()
                                        })
                                        .child(format!("{base_val:.2}")),
                                )
                            })
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .px_2p5()
                                    .py_1()
                                    .rounded_md()
                                    .bg(ae::graph_ok_bg())
                                    .border_1()
                                    .border_color(ae::green())
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(ae::graph_ok_text())
                                            .child("Output:"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_bold()
                                            .text_color(ae::graph_ok_value())
                                            .child(format!("{evaluated_out:.2}")),
                                    ),
                            ),
                    ),
            )
            .child(
                // Row 2: graph actions (node palette lives in the sidebar).
                h_flex()
                    .w_full()
                    .h(px(30.))
                    .px_3()
                    .gap_1p5()
                    .items_center()
                    .bg(cx.theme().muted)
                    .child(div().flex_grow(1.0))
                    .child({
                        let has_copied = this_copied_link.is_some();
                        let ent_pl = ent_paste_link.clone();
                        div()
                            .id("paste_property_link_btn")
                            .test_support()
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .bg(if has_copied {
                                ae::graph_danger_hover_bg()
                            } else {
                                ae::graph_control()
                            })
                            .border_1()
                            .border_color(if has_copied {
                                ae::graph_red()
                            } else {
                                ae::graph_border_strong()
                            })
                            .hover(|s| {
                                s.bg(ae::graph_danger_hover())
                                    .text_color(ae::graph_danger_hover_fg())
                            })
                            .cursor_pointer()
                            .text_xs()
                            .text_color(if has_copied {
                                ae::graph_danger_text()
                            } else {
                                ae::graph_muted()
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                cx.stop_propagation();
                                ent_pl.update(cx, |this, cx| {
                                    this.paste_copied_property_link(cx);
                                });
                            })
                            .child("Paste Property Link")
                    })
                    .child(
                        div()
                            .id("reset_graph_btn")
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .bg(cx.theme().secondary)
                            .hover(|s| {
                                s.bg(ae::graph_danger_hover())
                                    .text_color(ae::graph_danger_hover_fg())
                            })
                            .border_1()
                            .border_color(cx.theme().border)
                            .cursor_pointer()
                            .text_xs()
                            .text_color(cx.theme().foreground)
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                cx.stop_propagation();
                                ent_reset.update(cx, |this, cx| {
                                    this.reset_graph(cx);
                                });
                            })
                            .child("Reset Graph"),
                    ),
            )
    }

    /// Sidebar palette sections: (category, [(button label, kind ctor)]).
    /// Each ctor builds the node's default wiring-free kind.
    const PALETTE_SECTIONS: &'static [PaletteEntry] = &[
        (
            "Value",
            &[
                ("Math", || NodeKind::Math {
                    op: MathOp::Multiply,
                    default_b: 1.0,
                }),
                ("Lerp", || NodeKind::Lerp {
                    default_a: 0.0,
                    default_b: 1.0,
                }),
                ("Clamp", || NodeKind::Clamp { min: 0.0, max: 1.0 }),
                ("Remap", || NodeKind::Remap {
                    in_min: 0.0,
                    in_max: 1.0,
                    out_min: 0.0,
                    out_max: 100.0,
                }),
                ("Smoothstep", || NodeKind::Smoothstep {
                    edge0: 0.0,
                    edge1: 1.0,
                }),
                ("Noise", || NodeKind::Noise {
                    frequency: 2.0,
                    amplitude: 50.0,
                }),
                ("Wave", || NodeKind::Wave {
                    wave_type: WaveType::Sine,
                    frequency: 1.0,
                    amplitude: 50.0,
                    offset: 0.0,
                }),
                ("Stepped", || NodeKind::Stepped { steps: 5.0 }),
                ("Float Curve", || NodeKind::FloatCurve {
                    points: project::modifier::default_float_curve_points(),
                    factor: 1.0,
                    value: 1.0,
                }),
            ],
        ),
        (
            "Color",
            &[
                ("Constant", || NodeKind::Constant {
                    mode: ConstantMode::Float,
                    value: 1.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                }),
                ("Blend", || NodeKind::Blend {
                    mode: GraphBlendMode::default(),
                    default_b: 0.0,
                }),
                ("Wgsl", || NodeKind::Wgsl {
                    code: "return color;".to_string(),
                }),
            ],
        ),
        (
            "Space",
            &[
                ("Transform", || NodeKind::Transform {
                    x: 0.0,
                    y: 0.0,
                    scale: 1.0,
                    rotation: 0.0,
                }),
                ("Tile", || NodeKind::Tile {
                    repeat_x: 2.0,
                    repeat_y: 2.0,
                }),
                ("Glow", || NodeKind::Glow {
                    radius: 0.05,
                    intensity: 1.0,
                }),
                ("Bloom", || NodeKind::Bloom {
                    threshold: 0.7,
                    radius: 0.05,
                    intensity: 1.0,
                }),
            ],
        ),
        (
            "Bus",
            &[
                ("Mk 2D", || NodeKind::MakeVector { dims: 2 }),
                ("Mk 3D", || NodeKind::MakeVector { dims: 3 }),
                ("Mk Color", || NodeKind::MakeColor),
                ("Brk 2D", || NodeKind::BreakVector { dims: 2 }),
                ("Brk 3D", || NodeKind::BreakVector { dims: 3 }),
                ("Brk Color", || NodeKind::BreakColor),
            ],
        ),
        ("Driver", &[]),
    ];

    /// Vertical accordion sidebar with one collapsible section per node
    /// category. Sections start collapsed (a clean category list); a
    /// header click toggles its section open/closed.
    fn render_node_palette(
        &self,
        entity: &Entity<Self>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let panel_for_search = entity.clone();
        let search_input =
            window.use_keyed_state("mg_palette_search_input", cx, move |window, cx| {
                let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search nodes..."));
                let subscription = cx.subscribe(&input, move |_, input, event: &InputEvent, cx| {
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    let value = input.read(cx).value().to_string();
                    panel_for_search.update(cx, |this, cx| {
                        this.palette_search = value;
                        cx.notify();
                    });
                });
                (input, subscription)
            });
        let query = self.palette_search.trim().to_lowercase();
        let searching = !query.is_empty();
        let matches_query = |label: &str| label.to_lowercase().contains(&query);
        let mut sections: Vec<AnyElement> = Vec::new();
        for (i, (cat, btns)) in Self::PALETTE_SECTIONS.iter().enumerate() {
            let cat_matches = searching && matches_query(cat);
            let show_btns = btns
                .iter()
                .any(|(label, _)| !searching || cat_matches || matches_query(label));
            let show_driver =
                *cat == "Driver" && (!searching || cat_matches || matches_query("Driver Link"));
            if searching && !show_btns && !show_driver {
                continue;
            }
            let mut body = v_flex().px_2().py_1().gap_1p5();
            for (label, ctor) in btns.iter() {
                if searching && !cat_matches && !matches_query(label) {
                    continue;
                }
                let ent_btn = entity.clone();
                let ctor = *ctor;
                body = body.child(self.toolbar_btn(
                    "",
                    label,
                    ent_btn,
                    move |this, cx| {
                        this.add_node(ctor(), cx);
                    },
                    cx,
                ));
            }
            if show_driver {
                let ent_drv = entity.clone();
                body = body.child(self.toolbar_btn(
                    "",
                    "Driver Link",
                    ent_drv,
                    move |this, cx| {
                        this.add_driver_node(cx);
                    },
                    cx,
                ));
            }
            let open = self.palette_open[i] || searching;
            let ent_hdr = entity.clone();
            let hdr = h_flex()
                .id(SharedString::from(format!("mg_pal_{i}_hdr")))
                .test_support()
                .w_full()
                .px_2()
                .py_1()
                .gap_1p5()
                .items_center()
                .cursor_pointer()
                .rounded_sm()
                .font_semibold()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .hover(|s| s.bg(cx.theme().accent))
                .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                    ent_hdr.update(cx, |this, cx| {
                        this.palette_open[i] = !this.palette_open[i];
                        cx.notify();
                    });
                })
                .child(div().w(px(10.)).child(if open { "▾" } else { "▸" }))
                .child(cat.to_uppercase());
            let content = if open {
                body.into_any_element()
            } else {
                div().into_any_element()
            };
            let section = v_flex()
                .rounded_sm()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(hdr)
                .into_any_element();
            sections.push(
                Collapsible::new()
                    .open(open)
                    .child(section)
                    .content(content)
                    .into_any_element(),
            );
        }

        // Dynamic "Effects" section: effect graphs only. A modifier graph
        // modulates one property's value; stock pixel effects belong to the
        // inline effect graph on an effect (where the Content socket is the
        // layer image). Every stock plug-in with a single-pass GPU twin is
        // one add-node button, grouped by its OFX panel category (colour
        // slots use panel defaults). Multi-pass / neighbour-dependent CPU
        // kernels (box blur/defocus, cleanup, denoise) stay in the layer
        // effect stack — as graph nodes they would be silent no-ops.
        if self.is_effect_graph {
            let eff_plugins: Vec<&StockPlugin> = StockPlugin::all()
                .iter()
                .filter(|p| p.graph_capable())
                .filter(|p| {
                    if !searching {
                        return true;
                    }
                    ofx_lookup(p.plugin_id()).is_some_and(|d| {
                        matches_query(d.label)
                            || matches_query(d.category.label())
                            || matches_query(p.plugin_id())
                    })
                })
                .collect();
            if searching && eff_plugins.is_empty() {
                // No effect nodes match the search.
            } else {
                let mut eff_body = v_flex().px_2().py_1().gap_1p5().child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Effects (GPU)"),
                );
                let mut last_cat: Option<OfxCategory> = None;
                for plugin in eff_plugins {
                    let desc = ofx_lookup(plugin.plugin_id()).expect("stock descriptor registered");
                    if last_cat != Some(desc.category) {
                        last_cat = Some(desc.category);
                        eff_body = eff_body.child(
                            div()
                                .pt_1()
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().muted_foreground)
                                .child(desc.category.label()),
                        );
                    }
                    let ent_btn = entity.clone();
                    let plugin = *plugin;
                    eff_body = eff_body.child(self.toolbar_btn(
                        "fx_",
                        desc.label,
                        ent_btn,
                        move |this, cx| {
                            let params = desc.params.iter().map(|p| p.default).collect();
                            this.add_node(NodeKind::StockOp { plugin, params }, cx);
                        },
                        cx,
                    ));
                }
                let ent_eff = entity.clone();
                let eff_hdr = h_flex()
                    .id(SharedString::from("mg_pal_eff_hdr"))
                    .test_support()
                    .w_full()
                    .px_2()
                    .py_1()
                    .gap_1p5()
                    .items_center()
                    .cursor_pointer()
                    .rounded_sm()
                    .font_semibold()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .hover(|s| s.bg(cx.theme().accent))
                    .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                        ent_eff.update(cx, |this, cx| {
                            this.effects_open = !this.effects_open;
                            cx.notify();
                        });
                    })
                    .child(
                        div()
                            .w(px(10.))
                            .child(if self.effects_open { "▾" } else { "▸" }),
                    )
                    .child("EFFECTS");
                let eff_open = self.effects_open || searching;
                let eff_content = if eff_open {
                    eff_body.into_any_element()
                } else {
                    div().into_any_element()
                };
                sections.push(
                    Collapsible::new()
                        .open(eff_open)
                        .child(
                            v_flex()
                                .rounded_sm()
                                .border_b_1()
                                .border_color(cx.theme().border)
                                .child(eff_hdr),
                        )
                        .content(eff_content)
                        .into_any_element(),
                );
            }
        }
        let search_bar = h_flex()
            .px_1p5()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .id("mg_palette_search")
                    .test_support()
                    .child(Input::new(&search_input.read(cx).0)),
            );
        let mut sidebar = v_flex()
            .id("node_palette_sidebar")
            .w(px(150.))
            .h_full()
            .flex_shrink_0()
            .bg(cx.theme().muted)
            .border_r_1()
            .border_color(cx.theme().border)
            .overflow_y_scroll()
            .child(search_bar);
        if searching && sections.is_empty() {
            sidebar = sidebar.child(
                div()
                    .px_2()
                    .py_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("No matching nodes"),
            );
        }
        sidebar.children(sections)
    }

    fn add_driver_node(&mut self, cx: &mut Context<Self>) {
        let copied = self.editor_state.read(cx).copied_property_link.clone();
        let (driver_layer_id, driver_prop_path) = match copied {
            Some((l, p)) => (l, p),
            None => (self.layer_id.clone(), "transform.rotation".to_string()),
        };
        self.add_node(
            NodeKind::DriverLink {
                driver_layer_id,
                driver_prop_path,
            },
            cx,
        );
    }

    /// Palette button. `id_prefix` keeps registry effect buttons unique when
    /// a static category exposes the same label (e.g. Posterize).
    fn toolbar_btn<F>(
        &self,
        id_prefix: &str,
        label: &'static str,
        entity: Entity<Self>,
        on_click: F,
        cx: &App,
    ) -> AnyElement
    where
        F: Fn(&mut Self, &mut Context<Self>) + 'static,
    {
        div()
            .id(SharedString::from(format!(
                "mg_add_{id_prefix}{}",
                label.replace(' ', "_").to_lowercase()
            )))
            .test_support()
            .px_2()
            .py_0p5()
            .rounded_sm()
            .bg(cx.theme().secondary)
            .hover(|s| {
                s.bg(cx.theme().accent)
                    .text_color(cx.theme().accent_foreground)
            })
            .border_1()
            .border_color(cx.theme().border)
            .cursor_pointer()
            .text_xs()
            .text_color(cx.theme().foreground)
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                cx.stop_propagation();
                entity.update(cx, |this, cx| {
                    on_click(this, cx);
                });
            })
            .child(label)
            .into_any_element()
    }

    fn render_canvas(&mut self, entity: &Entity<Self>, cx: &mut Context<Self>) -> impl IntoElement {
        let (pan_x, pan_y) = self.pan_offset;

        let ent_drag = entity.clone();
        let ent_up = entity.clone();
        let ent_pan_down = entity.clone();
        let ent_pan_up = entity.clone();
        let ent_pan_up_out = entity.clone();
        let ent_canvas_down = entity.clone();

        // Calculate positions of all sockets for wire rendering
        let mut socket_coords: HashMap<(String, String, bool), (f32, f32)> = HashMap::new();
        for node in &self.graph.nodes {
            let (nx, ny) = (node.pos_x + pan_x, node.pos_y + pan_y);
            let in_sockets = node.kind.input_sockets();
            let out_sockets = node.kind.output_sockets();
            // Outputs render first, inputs below them (Blender order).
            let in_offset = out_sockets.len() as f32 * 26.0;
            for (idx, out_name) in out_sockets.iter().enumerate() {
                let sx = nx + 186.0;
                let sy = ny + 41.0 + (idx as f32 * 26.0);
                socket_coords.insert((node.id.clone(), (*out_name).to_string(), false), (sx, sy));
            }
            for (idx, in_name) in in_sockets.iter().enumerate() {
                let sx = nx + 14.0;
                let sy = ny + 41.0 + in_offset + (idx as f32 * 26.0);
                socket_coords.insert((node.id.clone(), (*in_name).to_string(), true), (sx, sy));
            }
        }

        let mut canvas_div = div()
            .id("modifier_graph_canvas")
            .test_support()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(ae::graph_bg())
            // Click empty canvas cancels pending wire or deselects node
            .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                ent_canvas_down.update(cx, |this, cx| {
                    // Absolute canvas-space positions include the pan offset
                    // (wires and sockets are drawn panned); deltas below stay
                    // pan-free so panning never compounds into drags.
                    let (curr_x, curr_y) = this.cursor_canvas_abs(event.position);
                    if let Some(wire) = &this.connecting_wire {
                        let dist = ((curr_x - wire.start_x).powi(2)
                            + (curr_y - wire.start_y).powi(2))
                        .sqrt();
                        if dist > 8.0 {
                            this.connecting_wire = None;
                            cx.notify();
                        }
                    } else {
                        this.selected_node = None;
                        cx.notify();
                    }
                });
            })
            // Mouse move handler for dragging nodes and wires
            .on_mouse_move(move |event, _window, cx| {
                let (curr_x, curr_y) = event_to_canvas_pos(event.position);

                ent_drag.update(cx, |this, cx| {
                    let mut changed = false;
                    // Node drag
                    if let Some((node_id, mx, my, nx, ny)) = &this.dragging_node {
                        let dx = curr_x - *mx;
                        let dy = curr_y - *my;
                        if let Some(node) = this.graph.get_node_mut(node_id) {
                            node.pos_x = *nx + dx;
                            node.pos_y = *ny + dy;
                            changed = true;
                        }
                    }
                    // Wire drag (absolute position must match the panned
                    // socket coordinates the wire renders from)
                    let (wx, wy) = this.cursor_canvas_abs(event.position);
                    if let Some(wire) = &mut this.connecting_wire {
                        wire.cur_x = wx;
                        wire.cur_y = wy;
                        changed = true;
                    }
                    // Param scrub
                    if let Some((node_id, param_name, last_x, _)) = this.scrubbing_param.clone() {
                        let dx = curr_x - last_x;
                        if dx.abs() >= 1.0 {
                            this.apply_param_scrub(&node_id, &param_name, dx * 0.1, cx);
                            this.scrub_moved = true;
                            if let Some((_, _, lx, _)) = &mut this.scrubbing_param {
                                *lx = curr_x;
                            }
                            changed = true;
                        }
                    }
                    // Canvas pan
                    if let Some((mx, my, px, py)) = &this.panning_canvas {
                        let dx = curr_x - *mx;
                        let dy = curr_y - *my;
                        this.pan_offset = (*px + dx, *py + dy);
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                });
            })
            // Mouse up handler to finalize drag or drop wire
            .on_mouse_up(MouseButton::Left, move |event, _window, cx| {
                ent_up.update(cx, |this, cx| {
                    // Snap/finish positions are pan-inclusive canvas space
                    let (curr_x, curr_y) = this.cursor_canvas_abs(event.position);
                    if this.scrubbing_param.is_some() {
                        this.scrubbing_param = None;
                        this.scrub_moved = false;
                        this.sync_to_state(cx);
                    }
                    if this.dragging_node.is_some() {
                        this.dragging_node = None;
                        this.sync_to_state(cx);
                    }
                    if let Some(wire) = this.connecting_wire.clone() {
                        let (pan_x, pan_y) = this.pan_offset;
                        let connected =
                            this.try_finish_wire_connection(curr_x, curr_y, pan_x, pan_y, cx);
                        if !connected {
                            let dist = ((curr_x - wire.start_x).powi(2)
                                + (curr_y - wire.start_y).powi(2))
                            .sqrt();
                            if dist > 6.0 {
                                // Drag-dropped on empty canvas -> cancel wire
                                this.connecting_wire = None;
                                cx.notify();
                            }
                        }
                    }
                    if this.panning_canvas.is_some() {
                        this.panning_canvas = None;
                        cx.notify();
                    }
                });
            })
            // Canvas right-click for panning
            .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                let (curr_x, curr_y) = event_to_canvas_pos(event.position);
                ent_pan_down.update(cx, |this, cx| {
                    this.panning_canvas =
                        Some((curr_x, curr_y, this.pan_offset.0, this.pan_offset.1));
                    cx.notify();
                });
            })
            // Right-button release ends canvas panning. A right-click (no
            // drag) on empty canvas opens a small utility menu instead.
            .on_mouse_up(MouseButton::Right, move |event, _window, cx| {
                let (ex, ey) = event_to_canvas_pos(event.position);
                ent_pan_up.update(cx, |this, cx| {
                    if let Some((sx, sy, _, _)) = this.panning_canvas.take() {
                        let moved = ((ex - sx).powi(2) + (ey - sy).powi(2)).sqrt();
                        if moved < 6.0 {
                            this.open_context_menu(None, event.position, cx);
                        }
                    }
                    this.panning_canvas = None;
                    cx.notify();
                });
            })
            .on_mouse_up_out(MouseButton::Right, move |_event, _window, cx| {
                ent_pan_up_out.update(cx, |this, cx| {
                    if this.panning_canvas.is_some() {
                        this.panning_canvas = None;
                        cx.notify();
                    }
                });
            });

        // 0. Paint-time canvas origin recorder: cursor handlers map through
        // the measured origin instead of a hardcoded header height (the
        // toolbar row can wrap and grow the header). The same canvas paints
        // the subtle dotted workspace grid behind the nodes.
        let origin_store = self.canvas_origin.clone();
        let dot_color = ae::graph_dot();
        let dot_pan = (pan_x, pan_y);
        canvas_div = canvas_div.child(
            div().absolute().size_full().child(
                gpui::canvas(
                    move |_bounds, _window, _cx| {},
                    move |bounds, _, window, _cx| {
                        if let Ok(mut o) = origin_store.lock() {
                            *o = (bounds.origin.x / px(1.0), bounds.origin.y / px(1.0));
                        }
                        let spacing = 24.0;
                        let ox = bounds.origin.x / px(1.0);
                        let oy = bounds.origin.y / px(1.0);
                        let w = bounds.size.width / px(1.0);
                        let h = bounds.size.height / px(1.0);
                        let start_x = ox + (dot_pan.0 % spacing + spacing) % spacing;
                        let start_y = oy + (dot_pan.1 % spacing + spacing) % spacing;
                        let mut y = start_y;
                        while y < oy + h {
                            let mut x = start_x;
                            while x < ox + w {
                                window.paint_quad(
                                    gpui::fill(
                                        gpui::Bounds::new(
                                            gpui::point(px(x), px(y)),
                                            gpui::size(px(2.0), px(2.0)),
                                        ),
                                        dot_color,
                                    )
                                    .corner_radii(px(1.0)),
                                );
                                x += spacing;
                            }
                            y += spacing;
                        }
                    },
                )
                .size_full(),
            ),
        );

        // 3. Render Connecting Wires (beads and midpoint disconnect button)
        for conn in &self.graph.connections {
            if let (Some(&(x1, y1)), Some(&(x2, y2))) = (
                socket_coords.get(&(conn.from_node.clone(), conn.from_socket.clone(), false)),
                socket_coords.get(&(conn.to_node.clone(), conn.to_socket.clone(), true)),
            ) {
                // Wire colour = the value type the source socket carries.
                let wire_type = self
                    .graph
                    .get_node(&conn.from_node)
                    .map_or(SocketValueType::Dynamic, |n| {
                        socket_value_type(Some(&n.kind), &conn.from_socket)
                    });
                let wire_els = self.build_bezier_wire(
                    (x1, y1),
                    (x2, y2),
                    wire_type.color(),
                    Some((conn.to_node.clone(), conn.to_socket.clone())),
                    entity,
                );
                canvas_div = canvas_div.children(wire_els);
            }
        }

        // 4. Render Active Dragging Wire (from socket to cursor)
        if let Some(wire) = &self.connecting_wire {
            let drag_type = if wire.is_from_input {
                self.graph
                    .get_node(&wire.node_id)
                    .map_or(SocketValueType::Dynamic, |n| {
                        input_socket_type(Some(&n.kind), &wire.socket_name)
                    })
            } else {
                self.graph
                    .get_node(&wire.node_id)
                    .map_or(SocketValueType::Dynamic, |n| {
                        socket_value_type(Some(&n.kind), &wire.socket_name)
                    })
            };
            let drag_color = drag_type.color();
            if !wire.is_from_input {
                // From output socket to cursor
                if let Some(&(x1, y1)) =
                    socket_coords.get(&(wire.node_id.clone(), wire.socket_name.clone(), false))
                {
                    let wire_els = self.build_bezier_wire(
                        (x1, y1),
                        (wire.cur_x, wire.cur_y),
                        drag_color,
                        None,
                        entity,
                    );
                    canvas_div = canvas_div.children(wire_els);
                }
            } else {
                // From cursor to input socket
                if let Some(&(x2, y2)) =
                    socket_coords.get(&(wire.node_id.clone(), wire.socket_name.clone(), true))
                {
                    let wire_els = self.build_bezier_wire(
                        (wire.cur_x, wire.cur_y),
                        (x2, y2),
                        drag_color,
                        None,
                        entity,
                    );
                    canvas_div = canvas_div.children(wire_els);
                }
            }
        }

        // 5. Render Node Cards
        for node in &self.graph.nodes {
            let node_card = self.render_node_card(node, pan_x, pan_y, entity, cx);
            canvas_div = canvas_div.child(node_card);
        }

        canvas_div
    }

    /// Build one continuous stroked wire between two points (single canvas
    /// element tessellating the cubic — no bead divs), plus the optional
    /// midpoint disconnect badge overlay.
    fn build_bezier_wire(
        &self,
        from_pt: (f32, f32),
        to_pt: (f32, f32),
        bead_color: Rgba,
        disconnect_target: Option<(String, String)>,
        entity: &Entity<Self>,
    ) -> Vec<AnyElement> {
        let (x1, y1) = from_pt;
        let (x2, y2) = to_pt;
        let dx = (x2 - x1).abs().max(40.0) * 0.5;
        let p0 = (x1, y1);
        let p1 = (x1 + dx, y1);
        let p2 = (x2 - dx, y2);
        let p3 = (x2, y2);

        // Sample the cubic densely so the wire reads as one smooth curve.
        let steps = 32;
        let mut pts = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let it = 1.0 - t;
            pts.push((
                it * it * it * p0.0
                    + 3.0 * it * it * t * p1.0
                    + 3.0 * it * t * t * p2.0
                    + t * t * t * p3.0,
                it * it * it * p0.1
                    + 3.0 * it * it * t * p1.1
                    + 3.0 * it * t * t * p2.1
                    + t * t * t * p3.1,
            ));
        }

        let mut elements = Vec::with_capacity(2);
        let pad = 6.0;
        let min_x = pts.iter().map(|p| p.0).fold(f32::INFINITY, f32::min) - pad;
        let min_y = pts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min) - pad;
        let max_x = pts.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max) + pad;
        let max_y = pts.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max) + pad;
        let wire_id = match &disconnect_target {
            Some((to_node, to_sock)) => format!("wire_committed_{to_node}_{to_sock}"),
            None => "wire_drag".to_string(),
        };
        elements.push(
            div()
                .id(SharedString::from(wire_id))
                .test_support()
                .absolute()
                .left(px(min_x))
                .top(px(min_y))
                .w(px((max_x - min_x).max(1.0)))
                .h(px((max_y - min_y).max(1.0)))
                .child(
                    gpui::canvas(
                        move |_bounds, _window, _cx| {},
                        move |bounds, _, window, _cx| {
                            let ox = bounds.origin.x;
                            let oy = bounds.origin.y;
                            let shifted: Vec<gpui::Point<gpui::Pixels>> = pts
                                .iter()
                                .map(|p| gpui::point(px(p.0 - min_x) + ox, px(p.1 - min_y) + oy))
                                .collect();
                            if shifted.len() >= 2 {
                                let mut path = gpui::Path::new(shifted[0]);
                                for seg in shifted.windows(2) {
                                    crate::panels::draw_line_segment(
                                        &mut path, seg[0], seg[1], 2.0,
                                    );
                                }
                                window.paint_path(path, bead_color);
                            }
                        },
                    )
                    .size_full(),
                )
                .into_any_element(),
        );

        // Render disconnect badge at the midpoint of the wire
        if let Some((to_node, to_sock)) = disconnect_target {
            let mx = (x1 + x2) * 0.5;
            let my = (y1 + y2) * 0.5;

            let ent_disc = entity.clone();
            let tn = to_node.clone();
            let ts = to_sock.clone();

            let disconnect_btn = div()
                .id(SharedString::from(format!("disc_{}_{}", to_node, to_sock)))
                .test_support()
                .absolute()
                .left(px(mx - 7.0))
                .top(px(my - 7.0))
                .w(px(14.0))
                .h(px(14.0))
                .rounded_full()
                .bg(ae::graph_panel())
                .border_1()
                .border_color(ae::graph_border_strong())
                .hover(|s| {
                    s.bg(ae::graph_red())
                        .border_color(ae::graph_red())
                        .text_color(ae::on_accent())
                })
                .cursor_pointer()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(ae::graph_dim())
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    cx.stop_propagation();
                    ent_disc.update(cx, |this, cx| {
                        this.disconnect_socket(&tn, &ts, cx);
                    });
                })
                .child("×");

            elements.push(disconnect_btn.into_any_element());
        }

        elements
    }

    /// Render an individual node card with its sockets and inline parameters.
    fn render_node_card(
        &self,
        node: &ModifierNode,
        pan_x: f32,
        pan_y: f32,
        entity: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let node_id = node.id.clone();
        let (nx, ny) = (node.pos_x + pan_x, node.pos_y + pan_y);
        let is_selected = self.selected_node.as_deref() == Some(&node_id);

        // One calm teal-slate header for every node; a small family dot
        // keeps the category cue without loud banner blocks.
        let accent = match node.kind {
            NodeKind::GetLayerFactor
            | NodeKind::BaseValueIn
            | NodeKind::Constant { .. }
            | NodeKind::FloatCurve { .. } => ae::banner_blue().1,
            NodeKind::MakeVector { .. }
            | NodeKind::MakeColor
            | NodeKind::BreakVector { .. }
            | NodeKind::BreakColor => ae::banner_teal().1,
            NodeKind::Math { .. }
            | NodeKind::Lerp { .. }
            | NodeKind::Clamp { .. }
            | NodeKind::Remap { .. }
            | NodeKind::Smoothstep { .. } => ae::banner_purple().1,
            NodeKind::Noise { .. } | NodeKind::Wave { .. } | NodeKind::Stepped { .. } => {
                ae::banner_green().1
            }
            NodeKind::Blend { .. } => ae::banner_indigo().1,
            NodeKind::StockOp { .. } => ae::banner_magenta().1,
            NodeKind::Wgsl { .. } => ae::banner_indigo_slate().1,
            NodeKind::Transform { .. } | NodeKind::Tile { .. } => ae::banner_spatial().1,
            NodeKind::Glow { .. } | NodeKind::Bloom { .. } => ae::banner_amber().1,
            NodeKind::DriverLink { .. } => ae::banner_driver().1,
            NodeKind::Output => ae::graph_gold(),
        };

        let ent_drag = entity.clone();
        let ent_del = entity.clone();
        let ent_card_click = entity.clone();
        let ent_card_up = entity.clone();
        let ent_ctx_down = entity.clone();
        let nid_drag = node_id.clone();
        let nid_del = node_id.clone();
        let nid_card = node_id.clone();
        let nid_ctx = node_id.clone();
        let npos_x = node.pos_x;
        let npos_y = node.pos_y;

        let mut card = div()
            .id(SharedString::from(format!("node_card_{}", node.id)))
            .absolute()
            .left(px(nx))
            .top(px(ny))
            .w(px(200.0))
            .bg(ae::graph_node_bg())
            .rounded_md()
            .border_1()
            .border_color(if is_selected {
                ae::graph_blue()
            } else {
                ae::graph_border()
            })
            .shadow_md()
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                cx.stop_propagation();
                ent_card_click.update(cx, |this, cx| {
                    this.selected_node = Some(nid_card.clone());
                    cx.notify();
                });
            })
            .on_mouse_up(MouseButton::Left, move |event, _window, cx| {
                cx.stop_propagation();
                ent_card_up.update(cx, |this, cx| {
                    let (curr_x, curr_y) = this.cursor_canvas_abs(event.position);
                    if this.dragging_node.is_some() {
                        this.dragging_node = None;
                        this.sync_to_state(cx);
                    }
                    if this.connecting_wire.is_some() {
                        let (pan_x, pan_y) = this.pan_offset;
                        this.try_finish_wire_connection(curr_x, curr_y, pan_x, pan_y, cx);
                    }
                });
            })
            // Right-click on a node opens its context menu (right-drag on
            // the empty canvas still pans).
            .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                cx.stop_propagation();
                ent_ctx_down.update(cx, |this, cx| {
                    this.open_context_menu(Some(nid_ctx.clone()), event.position, cx);
                });
            });

        // 1. Header with title, drag handler, and delete button
        let is_output = matches!(node.kind, NodeKind::Output);
        // Effect-graph windows read the incoming node as "Content".
        let header_title = if matches!(node.kind, NodeKind::BaseValueIn) && self.is_effect_graph {
            "Content".to_string()
        } else {
            node.title.clone()
        };
        let header = h_flex()
            .w_full()
            .h(px(26.0))
            .px_2()
            .gap_1p5()
            .rounded_t_md()
            .bg(ae::graph_header())
            .justify_between()
            .items_center()
            .cursor_move()
            .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                cx.stop_propagation();
                let (curr_x, curr_y) = event_to_canvas_pos(event.position);
                ent_drag.update(cx, |this, cx| {
                    this.selected_node = Some(nid_drag.clone());
                    this.dragging_node = Some((nid_drag.clone(), curr_x, curr_y, npos_x, npos_y));
                    cx.notify();
                });
            })
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(accent))
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(ae::graph_node_title())
                            .child(header_title),
                    ),
            )
            .child(if !is_output {
                div()
                    .id(SharedString::from(format!("del_node_{}", node.id)))
                    .size(px(16.))
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(ae::graph_muted())
                    .hover(|s| s.bg(ae::graph_danger_hover()).text_color(ae::on_accent()))
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        cx.stop_propagation();
                        ent_del.update(cx, |this, cx| {
                            this.remove_node(&nid_del, cx);
                        });
                    })
                    .child("×")
            } else {
                div()
                    .id(SharedString::from(format!("output_star_{}", node.id)))
                    .text_xs()
                    .text_color(ae::graph_gold())
                    .child("★")
            });

        card = card.child(header);

        // 2. Sockets and parameters in one row layout, Blender-style:
        // outputs first (dot on the right), then inputs whose row doubles as
        // the parameter field (dot on the left, value pill on the right).
        let in_sockets = node.kind.input_sockets();
        let out_sockets = node.kind.output_sockets();

        let row_count = in_sockets.len() + out_sockets.len();
        if row_count > 0 {
            let mut rows = v_flex().w_full().py_1().px_2().gap_1();

            for out_name in out_sockets.iter() {
                rows = rows.child(
                    h_flex()
                        .w_full()
                        .h(px(22.0))
                        .justify_end()
                        .items_center()
                        .child(self.render_output_socket(&node_id, out_name, entity, cx)),
                );
            }

            for in_name in in_sockets.iter() {
                let field = match self.socket_param(&node.kind, in_name) {
                    Some(param) => {
                        if self.is_socket_wired(&node_id, in_name) {
                            div()
                                .text_xs()
                                .text_color(ae::graph_blue())
                                .child("driven")
                                .into_any_element()
                        } else {
                            self.param_widget(node_id.clone(), &param, entity.clone(), cx)
                        }
                    }
                    None => div().into_any_element(),
                };
                rows = rows.child(
                    h_flex()
                        .w_full()
                        .h(px(22.0))
                        .gap_1p5()
                        .items_center()
                        .child(
                            self.render_input_socket(&node_id, in_name, entity, cx)
                                .flex_1(),
                        )
                        .child(field),
                );
            }

            card = card.child(rows);
        }

        // 3. Non-socket controls (mode pickers, op pills, Wgsl code…).
        let params_widget = self.render_node_params(node, entity, cx);
        card = card.child(params_widget);

        card
    }

    /// Render an input socket on a node card.
    fn render_input_socket(
        &self,
        node_id: &str,
        socket_name: &'static str,
        entity: &Entity<Self>,
        _cx: &mut Context<Self>,
    ) -> Div {
        let nid = node_id.to_string();
        let sname = socket_name.to_string();

        // Connected input shows the incoming value's type; unwired shows the
        // type the socket expects.
        let type_hint = match self
            .graph
            .connections
            .iter()
            .find(|c| c.to_node == nid && c.to_socket == sname)
        {
            Some(conn) => self
                .graph
                .get_node(&conn.from_node)
                .map_or(SocketValueType::Dynamic, |n| {
                    socket_value_type(Some(&n.kind), &conn.from_socket)
                }),
            None => input_socket_type(self.graph.get_node(node_id).map(|n| &n.kind), socket_name),
        };
        let type_color = type_hint.color();

        let is_target_hover = self
            .connecting_wire
            .as_ref()
            .is_some_and(|w| !w.is_from_input && w.node_id != nid);

        let ent_down = entity.clone();
        let ent_up = entity.clone();
        let ent_rclick = entity.clone();
        let nid_down = nid.clone();
        let nid_rclick = nid.clone();
        let sname_down = sname.clone();
        let sname_rclick = sname.clone();

        let label =
            socket_display_label(self.graph.get_node(node_id).map(|n| &n.kind), socket_name);

        h_flex()
            .gap_1p5()
            .items_center()
            .cursor_pointer()
            .on_mouse_up(MouseButton::Left, move |event, _window, cx| {
                cx.stop_propagation();
                ent_up.update(cx, |this, cx| {
                    let (curr_x, curr_y) = this.cursor_canvas_abs(event.position);
                    let (pan_x, pan_y) = this.pan_offset;
                    this.try_finish_wire_connection(curr_x, curr_y, pan_x, pan_y, cx);
                });
            })
            .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                cx.stop_propagation();
                ent_down.update(cx, |this, cx| {
                    let (curr_x, curr_y) = this.cursor_canvas_abs(event.position);
                    let (pan_x, pan_y) = this.pan_offset;
                    if this.connecting_wire.is_some() {
                        this.try_finish_wire_connection(curr_x, curr_y, pan_x, pan_y, cx);
                    } else {
                        // If already connected, disconnect and pick up wire to reconnect!
                        if let Some(existing) = this
                            .graph
                            .connections
                            .iter()
                            .find(|c| c.to_node == nid_down && c.to_socket == sname_down)
                            .cloned()
                        {
                            this.disconnect_socket(&nid_down, &sname_down, cx);
                            this.connecting_wire = Some(WireDragState {
                                is_from_input: false,
                                node_id: existing.from_node,
                                socket_name: existing.from_socket,
                                cur_x: curr_x,
                                cur_y: curr_y,
                                start_x: curr_x,
                                start_y: curr_y,
                            });
                        } else {
                            // Start dragging from input socket to an output
                            this.connecting_wire = Some(WireDragState {
                                is_from_input: true,
                                node_id: nid_down.clone(),
                                socket_name: sname_down.clone(),
                                cur_x: curr_x,
                                cur_y: curr_y,
                                start_x: curr_x,
                                start_y: curr_y,
                            });
                        }
                        cx.notify();
                    }
                });
            })
            .on_mouse_down(MouseButton::Right, move |_event, _window, cx| {
                cx.stop_propagation();
                ent_rclick.update(cx, |this, cx| {
                    this.disconnect_socket(&nid_rclick, &sname_rclick, cx);
                });
            })
            .child(
                div()
                    .id(SharedString::from(format!(
                        "in_{}_{}",
                        node_id, socket_name
                    )))
                    .test_support()
                    .w(px(12.0))
                    .h(px(12.0))
                    .rounded_full()
                    .bg(if is_target_hover {
                        ae::graph_blue_hover()
                    } else {
                        type_color
                    })
                    .border_2()
                    .border_color(if is_target_hover {
                        ae::graph_blue_hover()
                    } else {
                        type_color
                    })
                    .hover(|s| {
                        s.bg(ae::graph_blue_hover())
                            .border_color(ae::graph_blue_hover())
                    }),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(if is_target_hover {
                        ae::graph_blue_hover()
                    } else {
                        type_color
                    })
                    .child(label),
            )
    }

    /// Render an output socket on a node card.
    fn render_output_socket(
        &self,
        node_id: &str,
        socket_name: &'static str,
        entity: &Entity<Self>,
        _cx: &mut Context<Self>,
    ) -> Div {
        let nid = node_id.to_string();
        let sname = socket_name.to_string();

        // Output sockets wear the type colour their wires carry.
        let type_color =
            socket_value_type(self.graph.get_node(node_id).map(|n| &n.kind), socket_name).color();

        let is_target_hover = self
            .connecting_wire
            .as_ref()
            .is_some_and(|w| w.is_from_input && w.node_id != nid);

        let ent_down = entity.clone();
        let ent_up = entity.clone();
        let ent_rclick = entity.clone();
        let nid_down = nid.clone();
        let nid_rclick = nid.clone();
        let sname_down = sname.clone();
        let sname_rclick = sname.clone();

        let out_label =
            socket_display_label(self.graph.get_node(node_id).map(|n| &n.kind), socket_name);

        h_flex()
            .gap_1p5()
            .items_center()
            .cursor_pointer()
            .on_mouse_up(MouseButton::Left, move |event, _window, cx| {
                cx.stop_propagation();
                ent_up.update(cx, |this, cx| {
                    let (curr_x, curr_y) = this.cursor_canvas_abs(event.position);
                    let (pan_x, pan_y) = this.pan_offset;
                    this.try_finish_wire_connection(curr_x, curr_y, pan_x, pan_y, cx);
                });
            })
            .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                cx.stop_propagation();
                ent_down.update(cx, |this, cx| {
                    let (curr_x, curr_y) = this.cursor_canvas_abs(event.position);
                    let (pan_x, pan_y) = this.pan_offset;
                    if this.connecting_wire.is_some() {
                        this.try_finish_wire_connection(curr_x, curr_y, pan_x, pan_y, cx);
                    } else {
                        this.connecting_wire = Some(WireDragState {
                            is_from_input: false,
                            node_id: nid_down.clone(),
                            socket_name: sname_down.clone(),
                            cur_x: curr_x,
                            cur_y: curr_y,
                            start_x: curr_x,
                            start_y: curr_y,
                        });
                        cx.notify();
                    }
                });
            })
            .on_mouse_down(MouseButton::Right, move |_event, _window, cx| {
                cx.stop_propagation();
                ent_rclick.update(cx, |this, cx| {
                    this.graph
                        .connections
                        .retain(|c| !(c.from_node == nid_rclick && c.from_socket == sname_rclick));
                    this.sync_to_state(cx);
                });
            })
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(if is_target_hover {
                        ae::graph_blue_hover()
                    } else {
                        type_color
                    })
                    .child(out_label),
            )
            .child(
                div()
                    .id(SharedString::from(format!(
                        "out_{}_{}",
                        node_id, socket_name
                    )))
                    .test_support()
                    .w(px(12.0))
                    .h(px(12.0))
                    .rounded_full()
                    .bg(if is_target_hover {
                        ae::graph_blue_hover()
                    } else {
                        type_color
                    })
                    .border_2()
                    .border_color(if is_target_hover {
                        ae::graph_blue_hover()
                    } else {
                        type_color
                    })
                    .hover(|s| {
                        s.bg(ae::graph_blue_hover())
                            .border_color(ae::graph_blue_hover())
                    }),
            )
    }

    /// Render inline interactive parameters inside a node card.
    fn render_node_params(
        &self,
        node: &ModifierNode,
        entity: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> Div {
        let nid = node.id.clone();
        let ent = entity.clone();

        match &node.kind {
            NodeKind::Constant {
                mode,
                value,
                g,
                b,
                a,
            } => {
                let m = *mode;
                let (v, gv, bv, av) = (*value, *g, *b, *a);
                let mut col = v_flex()
                    .w_full()
                    .px_2()
                    .py_1p5()
                    .gap_1()
                    .border_t_1()
                    .border_color(ae::graph_border());

                // Mode picker: Float / Int / Color / 2D / 3D
                let mut pills = h_flex().w_full().gap_1();
                pills = pills
                    .child(self.const_mode_btn(
                        "Float",
                        m == ConstantMode::Float,
                        ent.clone(),
                        nid.clone(),
                        ConstantMode::Float,
                        cx,
                    ))
                    .child(self.const_mode_btn(
                        "Int",
                        m == ConstantMode::Int,
                        ent.clone(),
                        nid.clone(),
                        ConstantMode::Int,
                        cx,
                    ))
                    .child(self.const_mode_btn(
                        "Color",
                        m == ConstantMode::Color,
                        ent.clone(),
                        nid.clone(),
                        ConstantMode::Color,
                        cx,
                    ))
                    .child(self.const_mode_btn(
                        "V2",
                        m == ConstantMode::Vec2,
                        ent.clone(),
                        nid.clone(),
                        ConstantMode::Vec2,
                        cx,
                    ))
                    .child(self.const_mode_btn(
                        "V3",
                        m == ConstantMode::Vec3,
                        ent.clone(),
                        nid.clone(),
                        ConstantMode::Vec3,
                        cx,
                    ));
                col = col.child(pills);

                let row = |this: &Self, label: &'static str, pname: &'static str, val: f32| {
                    h_flex()
                        .w_full()
                        .gap_1p5()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(ae::graph_muted())
                                .child(label),
                        )
                        .child(this.param_scrub_input(
                            nid.clone(),
                            SocketParam {
                                key: pname,
                                value: val,
                                range: None,
                            },
                            ent.clone(),
                            cx,
                        ))
                };
                match m {
                    ConstantMode::Float | ConstantMode::Int => {
                        col = col.child(row(self, "Value:", "value", v));
                    }
                    ConstantMode::Vec2 => {
                        col = col.child(row(self, "X:", "value", v));
                        col = col.child(row(self, "Y:", "g", gv));
                    }
                    ConstantMode::Vec3 => {
                        col = col.child(row(self, "X:", "value", v));
                        col = col.child(row(self, "Y:", "g", gv));
                        col = col.child(row(self, "Z:", "b", bv));
                    }
                    ConstantMode::Color => {
                        // Color widget: live swatch + hex; the channel rows
                        // expand under it so the card stays compact by default.
                        let nid_sw = nid.clone();
                        let ent_sw = ent.clone();
                        let open = self.expanded_color.as_deref() == Some(nid.as_str());
                        let hex = format!(
                            "#{:02X}{:02X}{:02X}",
                            (v.clamp(0.0, 1.0) * 255.0).round() as u8,
                            (gv.clamp(0.0, 1.0) * 255.0).round() as u8,
                            (bv.clamp(0.0, 1.0) * 255.0).round() as u8,
                        );
                        col = col.child(
                            h_flex()
                                .w_full()
                                .gap_1p5()
                                .items_center()
                                .child(
                                    div()
                                        .id(SharedString::from(format!("mg_color_{nid}")))
                                        .test_support()
                                        .flex_1()
                                        .h(px(18.))
                                        .rounded_sm()
                                        .border_1()
                                        .border_color(ae::graph_border_strong())
                                        .overflow_hidden()
                                        .cursor_pointer()
                                        .bg(Rgba {
                                            r: v,
                                            g: gv,
                                            b: bv,
                                            a: av.max(0.15),
                                        })
                                        .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                            cx.stop_propagation();
                                            ent_sw.update(cx, |this, cx| {
                                                this.expanded_color =
                                                    if this.expanded_color.as_deref()
                                                        == Some(nid_sw.as_str())
                                                    {
                                                        None
                                                    } else {
                                                        Some(nid_sw.clone())
                                                    };
                                                cx.notify();
                                            });
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(ae::graph_muted())
                                        .child(hex),
                                ),
                        );
                        if open {
                            col = col
                                .child(row(self, "R:", "value", v))
                                .child(row(self, "G:", "g", gv))
                                .child(row(self, "B:", "b", bv))
                                .child(row(self, "A:", "a", av));
                        }
                    }
                }
                col
            }

            NodeKind::Math { op, .. } => {
                let current_op = *op;
                let combo_id = nid.replace('-', "_");
                // Searchable op picker (retained per node, like the Blend mode
                // dropdown): one row instead of a button strip that overflows.
                v_flex()
                    .w_full()
                    .px_2()
                    .py_1p5()
                    .gap_1()
                    .border_t_1()
                    .border_color(ae::graph_border())
                    .child(
                        div()
                            .id(SharedString::from(format!("mg_math_combo_{combo_id}")))
                            .test_support()
                            .w_full()
                            .child(match self.math_combos.get(&nid) {
                                Some(cb) => {
                                    Combobox::new(cb).menu_width(px(190.)).into_any_element()
                                }
                                None => div()
                                    .text_xs()
                                    .text_color(ae::graph_muted())
                                    .child(current_op.label())
                                    .into_any_element(),
                            }),
                    )
            }

            NodeKind::Wave { wave_type, .. } => {
                let wt = *wave_type;
                let nid_wt1 = nid.clone();
                let nid_wt2 = nid.clone();
                let nid_wt3 = nid.clone();
                let ent_wt1 = ent.clone();
                let ent_wt2 = ent.clone();
                let ent_wt3 = ent.clone();

                v_flex()
                    .w_full()
                    .px_2()
                    .py_1p5()
                    .gap_1()
                    .border_t_1()
                    .border_color(ae::graph_border())
                    .child(
                        h_flex()
                            .w_full()
                            .gap_1()
                            .justify_between()
                            .child(self.wave_btn(
                                "Sine",
                                wt == WaveType::Sine,
                                ent_wt1,
                                nid_wt1,
                                WaveType::Sine,
                                cx,
                            ))
                            .child(self.wave_btn(
                                "Tri",
                                wt == WaveType::Triangle,
                                ent_wt2,
                                nid_wt2,
                                WaveType::Triangle,
                                cx,
                            ))
                            .child(self.wave_btn(
                                "Sqr",
                                wt == WaveType::Square,
                                ent_wt3,
                                nid_wt3,
                                WaveType::Square,
                                cx,
                            )),
                    )
            }

            NodeKind::Blend { mode, .. } => {
                let m = *mode;
                let combo_id = nid.replace('-', "_");
                v_flex()
                    .w_full()
                    .px_2()
                    .py_1p5()
                    .gap_1()
                    .border_t_1()
                    .border_color(ae::graph_border())
                    .child(
                        div()
                            .id(SharedString::from(format!("mg_blend_combo_{combo_id}")))
                            .test_support()
                            .w_full()
                            .child(match self.blend_combos.get(&nid) {
                                Some(cb) => {
                                    Combobox::new(cb).menu_width(px(150.)).into_any_element()
                                }
                                None => div()
                                    .text_xs()
                                    .text_color(ae::graph_muted())
                                    .child(m.label())
                                    .into_any_element(),
                            }),
                    )
            }

            NodeKind::FloatCurve { points, .. } => {
                self.render_float_curve_widget(&nid, points, entity)
            }

            NodeKind::StockOp {
                plugin: StockPlugin::Curves,
                params,
            } => self.render_curves_widget(&nid, params, entity),

            NodeKind::Wgsl { code } => self.render_wgsl_params(&nid, code, entity, cx),

            NodeKind::DriverLink {
                driver_layer_id,
                driver_prop_path,
            } => {
                let dl = driver_layer_id.clone();
                let dp = driver_prop_path.clone();
                h_flex()
                    .w_full()
                    .px_2()
                    .py_1p5()
                    .border_t_1()
                    .border_color(ae::graph_border())
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .w(px(14.))
                            .h(px(14.))
                            .items_center()
                            .justify_center()
                            .text_color(ae::graph_red())
                            .child(IconName::Link),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(ae::graph_red_soft())
                            .child(format!("{} · {}", dl, dp)),
                    )
            }

            _ => div(),
        }
    }

    /// Curves node widget: live tone-response plot with one drag handle per
    /// zone lift. Renders only for the Curves stock plug-in, whose five
    /// params are the zone gains the CPU/GPU kernels blend by.
    fn render_curves_widget(&self, node_id: &str, params: &[f32], entity: &Entity<Self>) -> Div {
        const PLOT_H: f32 = 54.0;
        const ZONES: [f32; 5] = [0.1, 0.3, 0.5, 0.7, 0.9];
        let desc = StockPlugin::Curves.descriptor();
        let lifts: [f32; 5] =
            std::array::from_fn(|i| params.get(i).copied().unwrap_or(desc.params[i].default));
        let grade = move |x: f32| {
            let mut y = x;
            for (lift, z) in lifts.iter().zip(ZONES.iter()) {
                let w = (1.0 - ((x - z).abs() / 0.35)).clamp(0.0, 1.0);
                y += lift / 100.0 * w * 0.6;
            }
            y.clamp(0.0, 1.0)
        };
        let curves: Vec<(f32, f32)> = (0..=24)
            .map(|i| {
                let u = i as f32 / 24.0;
                (u, grade(u))
            })
            .collect();

        let ent_move = entity.clone();
        let ent_up = entity.clone();
        let nid_move = node_id.to_string();
        let mut plot = div()
            .id(SharedString::from(format!("mg_curve_{node_id}")))
            .test_support()
            .relative()
            .w_full()
            .h(px(PLOT_H))
            .rounded_sm()
            .overflow_hidden()
            .bg(ae::graph_panel())
            .border_1()
            .border_color(ae::graph_border())
            .cursor_grab()
            .on_mouse_move(move |event, _w, cx| {
                let y = event.position.y / px(1.0);
                let nid = nid_move.clone();
                ent_move.update(cx, |this, cx| {
                    let Some((id, zone, start_y, start_lift)) = this.curve_scrub.clone() else {
                        return;
                    };
                    if id != nid {
                        return;
                    }
                    let lift = (start_lift - (y - start_y) * (100.0 / (0.6 * PLOT_H)))
                        .clamp(-100.0, 100.0);
                    this.apply_param_value(&id, desc.params[zone].name, lift, cx);
                });
            })
            .on_mouse_up(MouseButton::Left, move |_e, _w, cx| {
                cx.stop_propagation();
                ent_up.update(cx, |this, cx| {
                    this.curve_scrub = None;
                    cx.notify();
                });
            });
        plot = plot.child(
            gpui::canvas(
                move |bounds: gpui::Bounds<gpui::Pixels>, _window, _cx| bounds,
                move |_bounds, b: gpui::Bounds<gpui::Pixels>, window, _cx| {
                    let w = (b.size.width / gpui::px(1.0)).max(1.0);
                    let h = (b.size.height / gpui::px(1.0)).max(1.0);
                    let ox = b.origin.x / gpui::px(1.0);
                    let oy = b.origin.y / gpui::px(1.0);
                    let to_px = |u: f32, v: f32| {
                        gpui::point(gpui::px(ox + u * w), gpui::px(oy + (1.0 - v) * h))
                    };
                    let mut path = gpui::Path::new(to_px(curves[0].0, curves[0].1));
                    for seg in curves.windows(2) {
                        crate::panels::draw_line_segment(
                            &mut path,
                            to_px(seg[0].0, seg[0].1),
                            to_px(seg[1].0, seg[1].1),
                            1.5,
                        );
                    }
                    window.paint_path(
                        path,
                        gpui::Rgba {
                            r: 0.38,
                            g: 0.74,
                            b: 0.98,
                            a: 0.95,
                        },
                    );
                },
            )
            .absolute()
            .size_full(),
        );
        for (i, z) in ZONES.iter().enumerate() {
            let ent_h = entity.clone();
            let nid_h = node_id.to_string();
            let lift = lifts[i];
            let top = (1.0 - grade(*z)) * PLOT_H - 4.0;
            plot = plot.child(
                div()
                    .id(SharedString::from(format!("mg_curve_pt_{node_id}_{i}")))
                    .test_support()
                    .absolute()
                    .left(relative(*z))
                    .top(px(top))
                    .ml(px(-4.))
                    .mt(px(-4.))
                    .w(px(8.))
                    .h(px(8.))
                    .rounded_full()
                    .bg(ae::graph_blue())
                    .border_1()
                    .border_color(ae::on_accent())
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |event, _w, cx| {
                        cx.stop_propagation();
                        let start_y = event.position.y / px(1.0);
                        ent_h.update(cx, |this, cx| {
                            this.commit_open_param_edit(cx);
                            this.curve_scrub = Some((nid_h.clone(), i, start_y, lift));
                            cx.notify();
                        });
                    }),
            );
        }
        v_flex()
            .w_full()
            .px_2()
            .py_1p5()
            .border_t_1()
            .border_color(ae::graph_border())
            .child(plot)
    }

    /// Blender-style Float Curve widget: grid plot of the PCHIP control
    /// points with draggable handles, a zoom/fit/remove toolbar and an
    /// X/Y readout of the selected point. Factor/Value stay on the
    /// socket rows above (their stored params).
    fn render_float_curve_widget(
        &self,
        node_id: &str,
        points: &[[f32; 2]],
        entity: &Entity<Self>,
    ) -> Div {
        const PLOT_H: f32 = 104.0;
        const PLOT_W: f32 = 182.0;
        let zoom = self
            .float_curve_zoom
            .get(node_id)
            .copied()
            .unwrap_or(1.0)
            .clamp(1.0, 8.0);
        let span = 1.0 / zoom;
        let lo = 0.5 - span / 2.0;
        let sel = if points.is_empty() {
            0
        } else {
            self.float_curve_selected
                .get(node_id)
                .copied()
                .unwrap_or(points.len() - 1)
                .min(points.len() - 1)
        };
        let sel_pt = points.get(sel).copied().unwrap_or([0.0, 0.0]);
        let samples: Vec<(f32, f32)> = (0..=32)
            .map(|i| {
                let x = lo + span * (i as f32 / 32.0);
                (x, eval_float_curve(points, x))
            })
            .collect();

        let ent_move = entity.clone();
        let ent_up = entity.clone();
        let nid_move = node_id.to_string();
        let mut plot = div()
            .id(SharedString::from(format!("mg_float_curve_{node_id}")))
            .test_support()
            .relative()
            .w_full()
            .h(px(PLOT_H))
            .rounded_sm()
            .overflow_hidden()
            .bg(ae::graph_panel())
            .border_1()
            .border_color(ae::graph_border())
            .cursor_grab()
            .on_mouse_move(move |event, _w, cx| {
                let mx = event.position.x / px(1.0);
                let my = event.position.y / px(1.0);
                let nid = nid_move.clone();
                ent_move.update(cx, |this, cx| {
                    let Some((id, idx, sx, sy, start)) = this.float_curve_drag.clone() else {
                        return;
                    };
                    if id != nid {
                        return;
                    }
                    let z = this
                        .float_curve_zoom
                        .get(&id)
                        .copied()
                        .unwrap_or(1.0)
                        .clamp(1.0, 8.0);
                    let sp = 1.0 / z;
                    let mut pt = [
                        (start[0] + (mx - sx) / PLOT_W * sp).clamp(0.0, 1.0),
                        (start[1] - (my - sy) / PLOT_H * sp).clamp(0.0, 1.0),
                    ];
                    if let Some(n) = this.graph.get_node_mut(&id) {
                        if let NodeKind::FloatCurve { points, .. } = &mut n.kind {
                            if idx == 0 || idx + 1 == points.len() {
                                pt[0] = points[idx][0];
                            } else if idx > 0 && idx + 1 < points.len() {
                                let lo_x = (points[idx - 1][0] + 0.01).min(1.0);
                                let hi_x = (points[idx + 1][0] - 0.01).max(lo_x);
                                pt[0] = pt[0].clamp(lo_x, hi_x);
                            }
                            if idx < points.len() {
                                points[idx] = pt;
                            }
                        }
                    }
                    this.float_curve_selected.insert(id.clone(), idx);
                    this.sync_to_state_inner(cx, false);
                    cx.notify();
                });
            })
            .on_mouse_up(MouseButton::Left, move |_e, _w, cx| {
                cx.stop_propagation();
                ent_up.update(cx, |this, cx| {
                    this.float_curve_drag = None;
                    cx.notify();
                });
            });
        let grid: Vec<f32> = (0..=4).map(|i| lo + span * (i as f32 / 4.0)).collect();
        plot = plot.child(
            gpui::canvas(
                move |bounds: gpui::Bounds<gpui::Pixels>, _window, _cx| bounds,
                move |_bounds, b: gpui::Bounds<gpui::Pixels>, window, _cx| {
                    let w = (b.size.width / gpui::px(1.0)).max(1.0);
                    let h = (b.size.height / gpui::px(1.0)).max(1.0);
                    let ox = b.origin.x / gpui::px(1.0);
                    let oy = b.origin.y / gpui::px(1.0);
                    let frac = |v: f32| ((v - lo) / span).clamp(-0.5, 1.5);
                    let to_px = |u: f32, v: f32| {
                        gpui::point(
                            gpui::px(ox + frac(u) * w),
                            gpui::px(oy + (1.0 - frac(v)) * h),
                        )
                    };
                    let grid_color = gpui::Rgba {
                        r: 0.45,
                        g: 0.5,
                        b: 0.55,
                        a: 0.35,
                    };
                    for g in &grid {
                        let mut pv = gpui::Path::new(to_px(*g, lo));
                        crate::panels::draw_line_segment(
                            &mut pv,
                            to_px(*g, lo),
                            to_px(*g, lo + span),
                            1.0,
                        );
                        window.paint_path(pv, grid_color);
                        let mut ph = gpui::Path::new(to_px(lo, *g));
                        crate::panels::draw_line_segment(
                            &mut ph,
                            to_px(lo, *g),
                            to_px(lo + span, *g),
                            1.0,
                        );
                        window.paint_path(ph, grid_color);
                    }
                    let mut path = gpui::Path::new(to_px(samples[0].0, samples[0].1));
                    for seg in samples.windows(2) {
                        crate::panels::draw_line_segment(
                            &mut path,
                            to_px(seg[0].0, seg[0].1),
                            to_px(seg[1].0, seg[1].1),
                            2.0,
                        );
                    }
                    window.paint_path(
                        path,
                        gpui::Rgba {
                            r: 0.38,
                            g: 0.74,
                            b: 0.98,
                            a: 0.95,
                        },
                    );
                },
            )
            .absolute()
            .size_full(),
        );
        for (i, pt) in points.iter().enumerate() {
            let ent_h = entity.clone();
            let nid_h = node_id.to_string();
            let fx = ((pt[0] - lo) / span).clamp(0.0, 1.0);
            let fy = ((pt[1] - lo) / span).clamp(0.0, 1.0);
            let start_pt = *pt;
            let is_sel = i == sel;
            plot = plot.child(
                div()
                    .id(SharedString::from(format!("mg_fc_pt_{node_id}_{i}")))
                    .test_support()
                    .absolute()
                    .left(relative(fx))
                    .top(px((1.0 - fy) * PLOT_H - 5.0))
                    .ml(px(-5.))
                    .mt(px(-5.))
                    .w(px(10.))
                    .h(px(10.))
                    .rounded_full()
                    .bg(if is_sel {
                        ae::on_accent()
                    } else {
                        ae::graph_blue()
                    })
                    .border_1()
                    .border_color(ae::graph_blue())
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |event, _w, cx| {
                        cx.stop_propagation();
                        let sx = event.position.x / px(1.0);
                        let sy = event.position.y / px(1.0);
                        ent_h.update(cx, |this, cx| {
                            this.commit_open_param_edit(cx);
                            this.float_curve_selected.insert(nid_h.clone(), i);
                            this.float_curve_drag = Some((nid_h.clone(), i, sx, sy, start_pt));
                            cx.notify();
                        });
                    }),
            );
        }

        let tool = |what: &'static str, icon: IconName, entity: &Entity<Self>| {
            let ent = entity.clone();
            let nid_t = node_id.to_string();
            let what = what.to_string();
            div()
                .id(SharedString::from(format!("mg_fc_{what}_{node_id}")))
                .test_support()
                .w(px(22.))
                .h(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .bg(ae::graph_bg())
                .border_1()
                .border_color(ae::graph_border())
                .cursor_pointer()
                .text_color(ae::graph_muted())
                .hover(|s| s.bg(ae::graph_selected_bg()).text_color(ae::graph_blue()))
                .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                    cx.stop_propagation();
                    ent.update(cx, |this, cx| {
                        match what.as_str() {
                            "zoom_in" => {
                                let z = this.float_curve_zoom.get(&nid_t).copied().unwrap_or(1.0);
                                this.float_curve_zoom
                                    .insert(nid_t.clone(), (z * 1.5).clamp(1.0, 8.0));
                            }
                            "zoom_out" => {
                                let z = this.float_curve_zoom.get(&nid_t).copied().unwrap_or(1.0);
                                this.float_curve_zoom
                                    .insert(nid_t.clone(), (z / 1.5).clamp(1.0, 8.0));
                            }
                            "fit" => {
                                this.float_curve_zoom.insert(nid_t.clone(), 1.0);
                            }
                            "remove" => {
                                if let Some(n) = this.graph.get_node_mut(&nid_t) {
                                    if let NodeKind::FloatCurve { points, .. } = &mut n.kind {
                                        let s = this
                                            .float_curve_selected
                                            .get(&nid_t)
                                            .copied()
                                            .unwrap_or(points.len().saturating_sub(1));
                                        if points.len() > 2 && s > 0 && s + 1 < points.len() {
                                            points.remove(s);
                                            this.float_curve_selected.insert(nid_t.clone(), s - 1);
                                        }
                                    }
                                }
                                this.sync_to_state(cx);
                            }
                            _ => {}
                        }
                        cx.notify();
                    });
                })
                .child(icon)
        };

        v_flex()
            .w_full()
            .px_2()
            .py_1p5()
            .gap_1()
            .border_t_1()
            .border_color(ae::graph_border())
            .child(
                h_flex()
                    .w_full()
                    .gap_1()
                    .items_center()
                    .child(tool("zoom_in", IconName::Plus, entity))
                    .child(tool("zoom_out", IconName::Minus, entity))
                    .child(tool("fit", IconName::Maximize2, entity))
                    .child(tool("remove", IconName::Trash, entity)),
            )
            .child(plot)
            .child(
                div()
                    .id(SharedString::from(format!(
                        "mg_float_curve_readout_{node_id}"
                    )))
                    .test_support()
                    .text_size(px(10.))
                    .text_color(ae::graph_muted())
                    .child(format!("X {:.5}  Y {:.5}", sel_pt[0], sel_pt[1])),
            )
    }

    /// Shared scrub-row stack for the spatial nodes (Transform/Tile/Glow/
    /// Bloom): label + param pill per row.
    /// Inline value editor for an input socket: (stored param key, value,
    /// value). `None` for pure data inputs (colour buses, vectors, Wgsl p0..).
    fn socket_param(&self, kind: &NodeKind, socket: &str) -> Option<SocketParam> {
        let plain = |key, value| SocketParam {
            key,
            value,
            range: None,
        };
        Some(match (kind, socket) {
            (NodeKind::Math { default_b, .. }, "b") => plain("default_b", *default_b),
            (NodeKind::Lerp { default_a, .. }, "a") => plain("default_a", *default_a),
            (NodeKind::Lerp { default_b, .. }, "b") => plain("default_b", *default_b),
            (NodeKind::Clamp { min, .. }, "min") => plain("min", *min),
            (NodeKind::Clamp { max, .. }, "max") => plain("max", *max),
            (NodeKind::Remap { in_min, .. }, "in_min") => plain("in_min", *in_min),
            (NodeKind::Remap { in_max, .. }, "in_max") => plain("in_max", *in_max),
            (NodeKind::Remap { out_min, .. }, "out_min") => plain("out_min", *out_min),
            (NodeKind::Remap { out_max, .. }, "out_max") => plain("out_max", *out_max),
            (NodeKind::Smoothstep { edge0, .. }, "edge0") => plain("edge0", *edge0),
            (NodeKind::Smoothstep { edge1, .. }, "edge1") => plain("edge1", *edge1),
            (NodeKind::Noise { frequency, .. }, "freq") => plain("frequency", *frequency),
            (NodeKind::Noise { amplitude, .. }, "amp") => plain("amplitude", *amplitude),
            (NodeKind::Wave { frequency, .. }, "freq") => plain("frequency", *frequency),
            (NodeKind::Wave { amplitude, .. }, "amp") => plain("amplitude", *amplitude),
            (NodeKind::Stepped { steps }, "steps") => plain("steps", *steps),
            (NodeKind::Blend { default_b, .. }, "b") => plain("default_b", *default_b),
            (NodeKind::StockOp { plugin, params }, sock) => {
                let i = sock.strip_prefix('p')?.parse::<usize>().ok()?;
                let p = plugin.descriptor().params.get(i)?;
                SocketParam {
                    key: p.name,
                    value: params.get(i).copied().unwrap_or(p.default),
                    range: Some(ParamRange::ofx(p)),
                }
            }
            // Spatial nodes keep stored WGSL semantics (UV offsets,
            // multiplier scale, radian rotation, 0..1-ish glow/bloom); pills
            // show effect-panel units (%, degrees, Tiles) via round-trip
            // display conversions in apply_param_value/scrub.
            (NodeKind::FloatCurve { factor, .. }, "factor") => plain("factor", *factor),
            (NodeKind::FloatCurve { value, .. }, "value") => plain("value", *value),
            (NodeKind::Transform { x, .. }, "x") => SocketParam {
                key: "x",
                value: x * 100.0,
                range: Some(ParamRange {
                    min: -500.0,
                    max: 500.0,
                    unit: "",
                    decimals: 0,
                }),
            },
            (NodeKind::Transform { y, .. }, "y") => SocketParam {
                key: "y",
                value: y * 100.0,
                range: Some(ParamRange {
                    min: -500.0,
                    max: 500.0,
                    unit: "",
                    decimals: 0,
                }),
            },
            (NodeKind::Transform { scale, .. }, "scale") => SocketParam {
                key: "scale",
                value: scale * 100.0,
                range: Some(ParamRange {
                    min: 1.0,
                    max: 400.0,
                    unit: "%",
                    decimals: 0,
                }),
            },
            (NodeKind::Transform { rotation, .. }, "rotation") => SocketParam {
                key: "rotation",
                value: rotation.to_degrees(),
                range: Some(ParamRange {
                    min: -360.0,
                    max: 360.0,
                    unit: "°",
                    decimals: 0,
                }),
            },
            (NodeKind::Tile { repeat_x, .. }, "repeat_x") => SocketParam {
                key: "repeat_x",
                value: *repeat_x,
                range: Some(ParamRange {
                    min: 1.0,
                    max: 32.0,
                    unit: "",
                    decimals: 2,
                }),
            },
            (NodeKind::Tile { repeat_y, .. }, "repeat_y") => SocketParam {
                key: "repeat_y",
                value: *repeat_y,
                range: Some(ParamRange {
                    min: 1.0,
                    max: 32.0,
                    unit: "",
                    decimals: 2,
                }),
            },
            (NodeKind::Glow { radius, .. }, "radius") => SocketParam {
                key: "radius",
                value: radius * 240.0,
                range: Some(ParamRange {
                    min: 0.0,
                    max: 60.0,
                    unit: "",
                    decimals: 0,
                }),
            },
            (NodeKind::Glow { intensity, .. }, "intensity") => SocketParam {
                key: "intensity",
                value: intensity * 50.0,
                range: Some(ParamRange {
                    min: 0.0,
                    max: 100.0,
                    unit: "%",
                    decimals: 0,
                }),
            },
            (NodeKind::Bloom { threshold, .. }, "threshold") => SocketParam {
                key: "threshold",
                value: threshold * 100.0,
                range: Some(ParamRange {
                    min: 0.0,
                    max: 100.0,
                    unit: "%",
                    decimals: 0,
                }),
            },
            (NodeKind::Bloom { radius, .. }, "radius") => SocketParam {
                key: "radius",
                value: radius * 200.0,
                range: Some(ParamRange {
                    min: 0.0,
                    max: 100.0,
                    unit: "",
                    decimals: 0,
                }),
            },
            (NodeKind::Bloom { intensity, .. }, "intensity") => SocketParam {
                key: "intensity",
                value: intensity * 40.0,
                range: Some(ParamRange {
                    min: 0.0,
                    max: 100.0,
                    unit: "%",
                    decimals: 0,
                }),
            },
            _ => return None,
        })
    }

    /// True when another node's output feeds this input socket (the stored
    /// param value is then overridden).
    fn is_socket_wired(&self, node_id: &str, socket: &str) -> bool {
        self.graph
            .connections
            .iter()
            .any(|c| c.to_node == node_id && c.to_socket == socket)
    }

    /// Wgsl node body: click-to-edit code pill + the shader signature hint.
    fn render_wgsl_params(
        &self,
        node_id: &str,
        code: &str,
        entity: &Entity<Self>,
        _cx: &mut Context<Self>,
    ) -> Div {
        let ent_open = entity.clone();
        let is_editing = self
            .editing_param
            .as_ref()
            .is_some_and(|(nid, pn)| nid == node_id && pn == "code");
        if is_editing {
            if let Some(editor) = self.param_editor.clone() {
                let ent_esc = entity.clone();
                return v_flex()
                    .w_full()
                    .px_2()
                    .py_1p5()
                    .gap_1()
                    .border_t_1()
                    .border_color(ae::graph_border())
                    .on_action(move |_: &Escape, _window, cx| {
                        ent_esc.update(cx, |this, cx| this.cancel_param_edit(cx));
                    })
                    .child(Input::new(&editor).w_full());
            }
        }
        let line = code.lines().next().unwrap_or("");
        let truncated: String = if line.chars().count() > 34 {
            format!("{}…", line.chars().take(34).collect::<String>())
        } else {
            line.to_string()
        };
        let display = if truncated.trim().is_empty() {
            "return color;".to_string()
        } else {
            truncated
        };
        let nid_open = node_id.to_string();
        v_flex()
            .w_full()
            .px_2()
            .py_1p5()
            .gap_1()
            .border_t_1()
            .border_color(ae::graph_border())
            .child(
                div()
                    .id(SharedString::from(format!("mg_wgsl_code_{node_id}")))
                    .test_support()
                    .w_full()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(ae::graph_bg())
                    .border_1()
                    .border_color(ae::graph_border())
                    .hover(|s| s.border_color(ae::graph_blue()))
                    .cursor_pointer()
                    .text_xs()
                    .text_color(ae::graph_node_title())
                    .child(display)
                    .on_mouse_down(MouseButton::Left, move |_ev, window, cx| {
                        cx.stop_propagation();
                        let nid = nid_open.clone();
                        ent_open.update(cx, |this, cx| this.begin_wgsl_code_edit(&nid, window, cx));
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(ae::graph_dim())
                    .child("fn(color, uv, p) -> vec4 — WGSL runs on the GPU (CPU passes through)"),
            )
    }

    /// Mode pill for a Constant node — swaps the component layout in place
    /// (wires survive because the node id never changes).
    fn const_mode_btn(
        &self,
        label: &'static str,
        active: bool,
        entity: Entity<Self>,
        node_id: String,
        target_mode: ConstantMode,
        _cx: &App,
    ) -> AnyElement {
        div()
            .id(SharedString::from(format!(
                "{}_{}",
                node_id.replace('-', "_"),
                label.to_lowercase()
            )))
            .test_support()
            .h(px(18.))
            .px_1p5()
            .rounded_sm()
            .flex()
            .items_center()
            .bg(if active {
                ae::graph_blue()
            } else {
                ae::graph_control()
            })
            .border_1()
            .border_color(if active {
                ae::graph_blue()
            } else {
                ae::graph_border()
            })
            .hover(|s| {
                s.bg(ae::graph_blue_hover())
                    .border_color(ae::graph_blue_hover())
                    .text_color(ae::graph_on_blue())
            })
            .cursor_pointer()
            .text_xs()
            .font_semibold()
            .text_color(if active {
                ae::graph_on_blue()
            } else {
                ae::graph_muted()
            })
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                cx.stop_propagation();
                let nid = node_id.clone();
                entity.update(cx, |this, cx| {
                    if let Some(n) = this.graph.get_node_mut(&nid) {
                        if let NodeKind::Constant {
                            mode,
                            value: _,
                            g: _,
                            b: _,
                            a,
                        } = &mut n.kind
                        {
                            if *mode != target_mode
                                && target_mode == ConstantMode::Color
                                && *a == 0.0
                            {
                                // Entering color mode without an alpha yet:
                                // default opaque so the constant isn't invisible.
                                *a = 1.0;
                            }
                            *mode = target_mode;
                            this.sync_to_state(cx);
                        }
                    }
                });
            })
            .child(label)
            .into_any_element()
    }

    fn wave_btn(
        &self,
        label: &'static str,
        active: bool,
        entity: Entity<Self>,
        node_id: String,
        target_wt: WaveType,
        _cx: &App,
    ) -> Div {
        div()
            .h(px(18.))
            .px_1p5()
            .rounded_sm()
            .flex()
            .items_center()
            .bg(if active {
                ae::graph_blue()
            } else {
                ae::graph_control()
            })
            .border_1()
            .border_color(if active {
                ae::graph_blue()
            } else {
                ae::graph_border()
            })
            .hover(|s| {
                s.bg(ae::graph_blue_hover())
                    .border_color(ae::graph_blue_hover())
                    .text_color(ae::graph_on_blue())
            })
            .cursor_pointer()
            .text_xs()
            .font_semibold()
            .text_color(if active {
                ae::graph_on_blue()
            } else {
                ae::graph_muted()
            })
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                cx.stop_propagation();
                let nid = node_id.clone();
                entity.update(cx, |this, cx| {
                    if let Some(n) = this.graph.get_node_mut(&nid) {
                        if let NodeKind::Wave { wave_type, .. } = &mut n.kind {
                            *wave_type = target_wt;
                            this.sync_to_state(cx);
                        }
                    }
                });
            })
            .child(label)
    }

    /// Render a socket param with the widget it declares: a bounded slider
    /// for OFX float params, the plain scrub pill otherwise.
    fn param_widget(
        &self,
        node_id: String,
        param: &SocketParam,
        entity: Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        self.param_scrub_input(node_id, *param, entity, cx)
    }

    fn param_scrub_input(
        &self,
        node_id: String,
        param: SocketParam,
        entity: Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        let SocketParam {
            key: param_name,
            value,
            range,
        } = param;
        let val_color = cx.theme().foreground;
        let nid_scrub = node_id.clone();
        let pname_scrub = param_name.to_string();
        let ent_scrub = entity.clone();
        let nid_up = node_id.clone();
        let pname_up = param_name.to_string();
        let ent_scrub_up = entity.clone();

        // Click (no drag) opens keyboard entry: render the live editor
        // instead of the value label, like timeline value pills.
        let is_editing = self
            .editing_param
            .as_ref()
            .is_some_and(|(nid, pn)| nid == &node_id && pn == param_name);
        if is_editing {
            if let Some(editor) = self.param_editor.clone() {
                let ent_esc = entity.clone();
                return div()
                    .id(SharedString::from(format!(
                        "mg_param_editor_{node_id}_{param_name}"
                    )))
                    .test_support()
                    .w(px(72.))
                    .on_action(move |_: &Escape, _window, cx| {
                        ent_esc.update(cx, |this, cx| {
                            this.cancel_param_edit(cx);
                        });
                    })
                    .child(Input::new(&editor).w_full())
                    .into_any_element();
            }
        }

        let mut pill = div()
            .id(SharedString::from(format!(
                "mg_param_{node_id}_{param_name}"
            )))
            .test_support()
            .relative()
            .overflow_hidden()
            .h(px(18.))
            .min_w(px(48.))
            .px_2()
            .rounded_sm()
            .bg(ae::graph_bg())
            .border_1()
            .border_color(ae::graph_border())
            .hover(|s| s.bg(ae::graph_selected_bg()).border_color(ae::graph_blue()))
            .cursor_col_resize()
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .font_medium()
            .text_color(val_color);
        if let Some(r) = range {
            let mut fill_color = ae::graph_blue();
            fill_color.a = 0.24;
            pill = pill.w(px(88.)).child(
                div()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .bottom(px(0.))
                    .w(relative(r.fill(value)))
                    .bg(fill_color),
            );
        }
        let label = range.map_or_else(|| format!("{value:.2}"), |r| r.text(value));
        pill.child(label)
            .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                cx.stop_propagation();
                let curr_x = event.position.x / px(1.0);
                let nid = nid_scrub.clone();
                let pname = pname_scrub.clone();
                ent_scrub.update(cx, |this, cx| {
                    // Committing a half-typed edit first keeps typed text
                    // from being silently lost when scrubbing elsewhere.
                    this.commit_open_param_edit(cx);
                    this.begin_graph_edit(cx);
                    this.scrubbing_param = Some((nid, pname, curr_x, value));
                    this.scrub_moved = false;
                    cx.notify();
                });
            })
            // Release without movement is a click, not a scrub: open
            // keyboard entry (handled on the pill itself so it never
            // depends on canvas bubbling).
            .on_mouse_up(MouseButton::Left, move |_event, window, cx| {
                cx.stop_propagation();
                let nid = nid_up.clone();
                let pname = pname_up.clone();
                ent_scrub_up.update(cx, |this, cx| {
                    let clicked = matches!(&this.scrubbing_param, Some((n, p, _, _)) if n == &nid && p == &pname)
                        && !this.scrub_moved;
                    if clicked {
                        this.scrubbing_param = None;
                        this.scrub_moved = false;
                        this.begin_param_value_edit(&nid, &pname, window, cx);
                    }
                });
            })
            .into_any_element()
    }

    /// Open keyboard entry for a node param, prefilled with its current
    /// value (mirrors the timeline value-pill editor).
    fn begin_param_value_edit(
        &mut self,
        node_id: &str,
        param_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = self
            .graph
            .get_node(node_id)
            .map(|n| match (&n.kind, param_name) {
                (NodeKind::Constant { value, .. }, "value") => *value,
                (NodeKind::Constant { g, .. }, "g") => *g,
                (NodeKind::Constant { b, .. }, "b") => *b,
                (NodeKind::Constant { a, .. }, "a") => *a,
                (NodeKind::Math { default_b, .. }, "default_b") => *default_b,
                (NodeKind::Lerp { default_a, .. }, "default_a") => *default_a,
                (NodeKind::Lerp { default_b, .. }, "default_b") => *default_b,
                (NodeKind::Clamp { min, .. }, "min") => *min,
                (NodeKind::Clamp { max, .. }, "max") => *max,
                (NodeKind::Remap { in_min, .. }, "in_min") => *in_min,
                (NodeKind::Remap { in_max, .. }, "in_max") => *in_max,
                (NodeKind::Remap { out_min, .. }, "out_min") => *out_min,
                (NodeKind::Remap { out_max, .. }, "out_max") => *out_max,
                (NodeKind::Smoothstep { edge0, .. }, "edge0") => *edge0,
                (NodeKind::Smoothstep { edge1, .. }, "edge1") => *edge1,
                (NodeKind::Noise { frequency, .. }, "frequency") => *frequency,
                (NodeKind::Noise { amplitude, .. }, "amplitude") => *amplitude,
                (NodeKind::Wave { frequency, .. }, "frequency") => *frequency,
                (NodeKind::Wave { amplitude, .. }, "amplitude") => *amplitude,
                (NodeKind::Blend { default_b, .. }, "default_b") => *default_b,
                (NodeKind::Stepped { steps }, "steps") => *steps,
                (NodeKind::FloatCurve { factor, .. }, "factor") => *factor,
                (NodeKind::FloatCurve { value, .. }, "value") => *value,
                (NodeKind::Transform { x, .. }, "x") => x * 100.0,
                (NodeKind::Transform { y, .. }, "y") => y * 100.0,
                (NodeKind::Transform { scale, .. }, "scale") => scale * 100.0,
                (NodeKind::Transform { rotation, .. }, "rotation") => rotation.to_degrees(),
                (NodeKind::Tile { repeat_x, .. }, "repeat_x") => *repeat_x,
                (NodeKind::Tile { repeat_y, .. }, "repeat_y") => *repeat_y,
                (NodeKind::Glow { radius, .. }, "radius") => radius * 240.0,
                (NodeKind::Glow { intensity, .. }, "intensity") => intensity * 50.0,
                (NodeKind::Bloom { threshold, .. }, "threshold") => threshold * 100.0,
                (NodeKind::Bloom { radius, .. }, "radius") => radius * 200.0,
                (NodeKind::Bloom { intensity, .. }, "intensity") => intensity * 40.0,
                (NodeKind::StockOp { plugin, params }, name) => {
                    let desc = plugin.descriptor();
                    desc.params
                        .iter()
                        .position(|p| p.name == name)
                        .map(|i| params.get(i).copied().unwrap_or(desc.params[i].default))
                        .unwrap_or(0.0)
                }
                _ => 0.0,
            })
            .unwrap_or(0.0);
        let text = if (initial - initial.round()).abs() < 1e-4 {
            format!("{}", initial.round() as i64)
        } else {
            format!("{initial:.2}")
        };
        let editor = cx.new(|cx| {
            let mut st = InputState::new(window, cx);
            st.set_value(text, window, cx);
            st.select_all(window, cx);
            st
        });
        let nid = node_id.to_string();
        let pname = param_name.to_string();
        let sub = cx.subscribe(
            &editor,
            move |this: &mut Self, input: Entity<InputState>, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.commit_open_param_edit(cx);
                    let _ = input;
                }
                _ => {}
            },
        );
        let handle = editor.read(cx).focus_handle(cx);
        self.editing_param = Some((nid, pname));
        self.param_editor = Some(editor);
        self.param_editor_sub = Some(sub);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Open keyboard entry for a Wgsl node's raw code (same editor
    /// machinery as param values; the commit path stores the string).
    fn begin_wgsl_code_edit(&mut self, node_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let initial = self
            .graph
            .get_node(node_id)
            .and_then(|n| match &n.kind {
                NodeKind::Wgsl { code } => Some(code.clone()),
                _ => None,
            })
            .unwrap_or_else(|| "return color;".to_string());
        let editor = cx.new(|cx| {
            let mut st = InputState::new(window, cx);
            st.set_value(initial, window, cx);
            st.select_all(window, cx);
            st
        });
        let nid = node_id.to_string();
        let sub = cx.subscribe(
            &editor,
            move |this: &mut Self, _input: Entity<InputState>, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.commit_open_param_edit(cx);
                }
                _ => {}
            },
        );
        let handle = editor.read(cx).focus_handle(cx);
        self.editing_param = Some((nid, "code".to_string()));
        self.param_editor = Some(editor);
        self.param_editor_sub = Some(sub);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Commit the open editor text as an absolute param value (Enter/Blur
    /// or starting to scrub elsewhere). Unparseable text keeps the old value.
    /// The `code` param commits the raw string into the Wgsl node instead.
    fn commit_open_param_edit(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.param_editor.clone() {
            let text = editor.read(cx).value().trim().to_string();
            if let Some((nid, pname)) = self.editing_param.clone() {
                if pname == "code" {
                    if let Some(n) = self.graph.get_node_mut(&nid) {
                        if let NodeKind::Wgsl { code } = &mut n.kind {
                            *code = text.clone();
                        }
                    }
                    self.sync_to_state(cx);
                }
            }
            if let (Ok(v), Some((nid, pname))) = (text.parse::<f32>(), self.editing_param.clone()) {
                self.apply_param_value(&nid, &pname, v, cx);
            }
        }
        self.editing_param = None;
        self.param_editor = None;
        self.param_editor_sub = None;
        cx.notify();
    }

    /// Close keyboard entry without further changes.
    fn cancel_param_edit(&mut self, cx: &mut Context<Self>) {
        self.editing_param = None;
        self.param_editor = None;
        self.param_editor_sub = None;
        cx.notify();
    }

    /// Set a node param to an absolute value (typed entry). Mirrors the
    /// per-param clamps in [`Self::apply_param_scrub`].
    pub(crate) fn apply_param_value(
        &mut self,
        node_id: &str,
        param_name: &str,
        value: f32,
        cx: &mut Context<Self>,
    ) {
        if !value.is_finite() {
            return;
        }
        if let Some(n) = self.graph.get_node_mut(node_id) {
            match (&mut n.kind, param_name) {
                (NodeKind::Constant { value: v, .. }, "value") => {
                    *v = value;
                }
                (NodeKind::Constant { g, .. }, "g") => {
                    *g = value;
                }
                (NodeKind::Constant { b, .. }, "b") => {
                    *b = value;
                }
                (NodeKind::Constant { a, .. }, "a") => {
                    *a = value;
                }
                (NodeKind::Math { default_b, .. }, "default_b") => {
                    *default_b = value;
                }
                (NodeKind::Lerp { default_a, .. }, "default_a") => *default_a = value,
                (NodeKind::Lerp { default_b, .. }, "default_b") => *default_b = value,
                (NodeKind::Clamp { min, .. }, "min") => *min = value,
                (NodeKind::Clamp { max, .. }, "max") => *max = value,
                (NodeKind::Remap { in_min, .. }, "in_min") => *in_min = value,
                (NodeKind::Remap { in_max, .. }, "in_max") => *in_max = value,
                (NodeKind::Remap { out_min, .. }, "out_min") => *out_min = value,
                (NodeKind::Remap { out_max, .. }, "out_max") => *out_max = value,
                (NodeKind::Smoothstep { edge0, .. }, "edge0") => *edge0 = value,
                (NodeKind::Smoothstep { edge1, .. }, "edge1") => *edge1 = value,
                (NodeKind::Noise { frequency, .. }, "frequency") => {
                    *frequency = value.max(0.01);
                }
                (NodeKind::Noise { amplitude, .. }, "amplitude") => *amplitude = value,
                (NodeKind::Wave { frequency, .. }, "frequency") => {
                    *frequency = value.max(0.01);
                }
                (NodeKind::Wave { amplitude, .. }, "amplitude") => *amplitude = value,
                (NodeKind::Blend { default_b, .. }, "default_b") => *default_b = value,
                (NodeKind::Stepped { steps }, "steps") => {
                    *steps = value.round().max(1.0);
                }
                (NodeKind::FloatCurve { factor, .. }, "factor") => *factor = value,
                (NodeKind::FloatCurve { value: v, .. }, "value") => *v = value,
                (NodeKind::Transform { x, .. }, "x") => *x = (value / 100.0).clamp(-5.0, 5.0),
                (NodeKind::Transform { y, .. }, "y") => *y = (value / 100.0).clamp(-5.0, 5.0),
                (NodeKind::Transform { scale, .. }, "scale") => {
                    *scale = (value.clamp(1.0, 400.0) / 100.0).max(0.01)
                }
                (NodeKind::Transform { rotation, .. }, "rotation") => {
                    *rotation = value.clamp(-360.0, 360.0).to_radians()
                }
                (NodeKind::Tile { repeat_x, .. }, "repeat_x") => *repeat_x = value.clamp(0.1, 32.0),
                (NodeKind::Tile { repeat_y, .. }, "repeat_y") => *repeat_y = value.clamp(0.1, 32.0),
                (NodeKind::Glow { radius, .. }, "radius") => {
                    *radius = (value.clamp(0.0, 60.0) / 240.0).max(0.0)
                }
                (NodeKind::Glow { intensity, .. }, "intensity") => {
                    *intensity = (value.clamp(0.0, 100.0) / 50.0).max(0.0)
                }
                (NodeKind::Bloom { threshold, .. }, "threshold") => {
                    *threshold = (value.clamp(0.0, 100.0) / 100.0).clamp(0.0, 1.0)
                }
                (NodeKind::Bloom { radius, .. }, "radius") => {
                    *radius = (value.clamp(0.0, 100.0) / 200.0).max(0.0)
                }
                (NodeKind::Bloom { intensity, .. }, "intensity") => {
                    *intensity = (value.clamp(0.0, 100.0) / 40.0).max(0.0)
                }
                (NodeKind::StockOp { plugin, params }, name) => {
                    let desc = plugin.descriptor();
                    let Some(idx) = desc.params.iter().position(|p| p.name == name) else {
                        return;
                    };
                    let p = &desc.params[idx];
                    while params.len() <= idx {
                        params.push(p.default);
                    }
                    params[idx] = value.clamp(p.min, p.max);
                }
                _ => return,
            }
            self.sync_to_state(cx);
        }
    }

    fn apply_param_scrub(
        &mut self,
        node_id: &str,
        param_name: &str,
        delta: f32,
        cx: &mut Context<Self>,
    ) {
        if let Some(n) = self.graph.get_node_mut(node_id) {
            match (&mut n.kind, param_name) {
                (NodeKind::Constant { value, .. }, "value") => {
                    *value += delta;
                }
                (NodeKind::Constant { g, .. }, "g") => {
                    *g += delta;
                }
                (NodeKind::Constant { b, .. }, "b") => {
                    *b += delta;
                }
                (NodeKind::Constant { a, .. }, "a") => {
                    *a += delta;
                }
                (NodeKind::Math { default_b, .. }, "default_b") => {
                    *default_b += delta;
                }
                (NodeKind::Lerp { default_a, .. }, "default_a") => *default_a += delta * 0.01,
                (NodeKind::Lerp { default_b, .. }, "default_b") => *default_b += delta * 0.01,
                (NodeKind::Clamp { min, .. }, "min") => *min += delta * 0.01,
                (NodeKind::Clamp { max, .. }, "max") => *max += delta * 0.01,
                (NodeKind::Remap { in_min, .. }, "in_min") => *in_min += delta * 0.01,
                (NodeKind::Remap { in_max, .. }, "in_max") => *in_max += delta * 0.01,
                (NodeKind::Remap { out_min, .. }, "out_min") => *out_min += delta * 0.01,
                (NodeKind::Remap { out_max, .. }, "out_max") => *out_max += delta * 0.01,
                (NodeKind::Smoothstep { edge0, .. }, "edge0") => *edge0 += delta * 0.01,
                (NodeKind::Smoothstep { edge1, .. }, "edge1") => *edge1 += delta * 0.01,
                (NodeKind::Noise { frequency, .. }, "frequency") => {
                    *frequency = (*frequency + delta * 0.1).max(0.01);
                }
                (NodeKind::Noise { amplitude, .. }, "amplitude") => *amplitude += delta * 0.1,
                (NodeKind::Wave { amplitude, .. }, "amplitude") => *amplitude += delta * 0.1,
                (NodeKind::Blend { default_b, .. }, "default_b") => *default_b += delta * 0.01,
                (NodeKind::Wave { frequency, .. }, "frequency") => {
                    *frequency = (*frequency + delta * 0.1).max(0.01);
                }
                (NodeKind::Stepped { steps }, "steps") => {
                    *steps = (*steps + delta * 0.2).round().max(1.0);
                }
                (NodeKind::FloatCurve { factor, .. }, "factor") => *factor += delta * 0.01,
                (NodeKind::FloatCurve { value, .. }, "value") => *value += delta * 0.01,
                (NodeKind::Transform { x, .. }, "x") => *x = (*x + delta * 0.05).clamp(-5.0, 5.0),
                (NodeKind::Transform { y, .. }, "y") => *y = (*y + delta * 0.05).clamp(-5.0, 5.0),
                (NodeKind::Transform { scale, .. }, "scale") => {
                    *scale = (*scale + delta * 0.02).clamp(0.01, 4.0)
                }
                (NodeKind::Transform { rotation, .. }, "rotation") => {
                    *rotation = (*rotation + (delta * 2.0).to_radians())
                        .clamp((-360.0f32).to_radians(), (360.0f32).to_radians())
                }
                (NodeKind::Tile { repeat_x, .. }, "repeat_x") => {
                    *repeat_x = (*repeat_x + delta * 0.05).clamp(0.1, 32.0)
                }
                (NodeKind::Tile { repeat_y, .. }, "repeat_y") => {
                    *repeat_y = (*repeat_y + delta * 0.05).clamp(0.1, 32.0)
                }
                (NodeKind::Glow { radius, .. }, "radius") => {
                    *radius = (*radius + delta * 0.00125).clamp(0.0, 0.25)
                }
                (NodeKind::Glow { intensity, .. }, "intensity") => {
                    *intensity = (*intensity + delta * 0.01).clamp(0.0, 2.0)
                }
                (NodeKind::Bloom { threshold, .. }, "threshold") => {
                    *threshold = (*threshold + delta * 0.005).clamp(0.0, 1.0)
                }
                (NodeKind::Bloom { radius, .. }, "radius") => {
                    *radius = (*radius + delta * 0.0025).clamp(0.0, 0.5)
                }
                (NodeKind::Bloom { intensity, .. }, "intensity") => {
                    *intensity = (*intensity + delta * 0.0125).clamp(0.0, 2.5)
                }
                (NodeKind::StockOp { plugin, params }, name) => {
                    let desc = plugin.descriptor();
                    if let Some(idx) = desc.params.iter().position(|p| p.name == name) {
                        let p = &desc.params[idx];
                        while params.len() <= idx {
                            params.push(p.default);
                        }
                        let step = ((p.max - p.min) / 200.0).max(0.001);
                        params[idx] = (params[idx] + delta * step).clamp(p.min, p.max);
                    }
                }
                _ => {}
            }
            // Gesture already checkpointed at scrub start (begin_graph_edit).
            self.sync_to_state_inner(cx, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        input_socket_type, socket_display_label, socket_value_type, ConstantMode, NodeKind,
        ParamRange, SocketValueType,
    };
    use project::ofx::OfxParamDescriptor;

    fn pd(name: &'static str, min: f32, max: f32) -> OfxParamDescriptor {
        OfxParamDescriptor {
            name,
            label: name,
            min,
            max,
            default: min,
        }
    }

    #[test]
    fn sockets_colour_by_value_type() {
        assert_eq!(
            socket_value_type(Some(&NodeKind::MakeVector { dims: 2 }), "value"),
            SocketValueType::Vec2
        );
        assert_eq!(
            socket_value_type(Some(&NodeKind::MakeVector { dims: 3 }), "value"),
            SocketValueType::Vec3
        );
        assert_eq!(
            socket_value_type(Some(&NodeKind::MakeColor), "value"),
            SocketValueType::Color
        );
        // Base content and blends are binding-dependent.
        assert_eq!(
            socket_value_type(Some(&NodeKind::BaseValueIn), "value"),
            SocketValueType::Dynamic
        );
        // Scalar families stay floats; Break exposes per-channel floats.
        assert_eq!(
            socket_value_type(
                Some(&NodeKind::Math {
                    op: project::modifier::MathOp::Add,
                    default_b: 0.0
                }),
                "result"
            ),
            SocketValueType::Scalar
        );
        assert_eq!(
            socket_value_type(Some(&NodeKind::BreakVector { dims: 2 }), "x"),
            SocketValueType::Scalar
        );
        let color = NodeKind::Constant {
            mode: ConstantMode::Color,
            value: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        };
        assert_eq!(
            socket_value_type(Some(&color), "value"),
            SocketValueType::Color
        );
        assert_eq!(
            socket_value_type(
                Some(&NodeKind::Transform {
                    x: 0.0,
                    y: 0.0,
                    scale: 1.0,
                    rotation: 0.0,
                }),
                "value"
            ),
            SocketValueType::Transform
        );
    }

    #[test]
    fn socket_value_types_have_distinct_colours_and_inputs() {
        let types = [
            SocketValueType::Scalar,
            SocketValueType::Vec2,
            SocketValueType::Vec3,
            SocketValueType::Color,
            SocketValueType::Transform,
            SocketValueType::Dynamic,
        ];
        let rgb = |c: gpui_kit::Rgba| (c.r.to_bits(), c.g.to_bits(), c.b.to_bits());
        for (i, a) in types.iter().enumerate() {
            for b in &types[i + 1..] {
                assert_ne!(
                    rgb(a.color()),
                    rgb(b.color()),
                    "{a:?} and {b:?} share a colour"
                );
            }
        }
        let mk2 = NodeKind::MakeVector { dims: 2 };
        let mk3 = NodeKind::MakeVector { dims: 3 };
        let mk_col = NodeKind::MakeColor;
        assert_eq!(input_socket_type(Some(&mk2), "x"), SocketValueType::Scalar);
        assert_eq!(input_socket_type(Some(&mk3), "z"), SocketValueType::Scalar);
        assert_eq!(
            input_socket_type(Some(&mk_col), "r"),
            SocketValueType::Scalar
        );
        assert_eq!(
            input_socket_type(Some(&NodeKind::BreakVector { dims: 2 }), "in"),
            SocketValueType::Vec2
        );
        assert_eq!(
            input_socket_type(Some(&NodeKind::BreakVector { dims: 3 }), "in"),
            SocketValueType::Vec3
        );
        assert_eq!(
            input_socket_type(Some(&NodeKind::BreakColor), "in"),
            SocketValueType::Color
        );
        let xf = NodeKind::Transform {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            rotation: 0.0,
        };
        assert_eq!(
            input_socket_type(Some(&xf), "color"),
            SocketValueType::Transform
        );
        assert_eq!(input_socket_type(Some(&xf), "x"), SocketValueType::Scalar);
        assert_eq!(
            socket_value_type(Some(&mk2), "value"),
            SocketValueType::Vec2
        );
        assert_eq!(
            socket_value_type(Some(&mk3), "value"),
            SocketValueType::Vec3
        );
        assert_eq!(
            socket_value_type(Some(&mk_col), "value"),
            SocketValueType::Color
        );
        // Spatial nodes wear the transform-bus colour on their colour input
        // and scalar on their numeric params.
        let glow = NodeKind::Glow {
            radius: 0.5,
            intensity: 1.0,
        };
        let bloom = NodeKind::Bloom {
            threshold: 0.7,
            radius: 0.5,
            intensity: 1.0,
        };
        assert_eq!(
            input_socket_type(Some(&glow), "color"),
            SocketValueType::Transform
        );
        assert_eq!(
            input_socket_type(Some(&glow), "radius"),
            SocketValueType::Scalar
        );
        assert_eq!(
            input_socket_type(Some(&bloom), "color"),
            SocketValueType::Transform
        );
        assert_eq!(
            input_socket_type(Some(&bloom), "threshold"),
            SocketValueType::Scalar
        );
        let stock = NodeKind::StockOp {
            plugin: project::stock::StockPlugin::Solid,
            params: Vec::new(),
        };
        let wgsl = NodeKind::Wgsl {
            code: String::new(),
        };
        let tile = NodeKind::Tile {
            repeat_x: 2.0,
            repeat_y: 2.0,
        };
        assert_eq!(
            input_socket_type(Some(&stock), "in"),
            SocketValueType::Color
        );
        assert_eq!(
            input_socket_type(Some(&stock), "p0"),
            SocketValueType::Scalar
        );
        assert_eq!(
            input_socket_type(Some(&wgsl), "color"),
            SocketValueType::Color
        );
        assert_eq!(
            input_socket_type(Some(&wgsl), "p0"),
            SocketValueType::Scalar
        );
        assert_eq!(
            input_socket_type(Some(&tile), "repeat_x"),
            SocketValueType::Scalar
        );
    }

    #[test]
    fn ofx_param_widgets_pick_units_and_readouts() {
        let pct = ParamRange::ofx(&pd("opacity", 0.0, 100.0));
        assert_eq!((pct.unit, pct.decimals), ("%", 0));
        assert_eq!(pct.text(50.0), "50%");
        assert!((pct.fill(25.0) - 0.25).abs() < 1e-6);

        let angle = ParamRange::ofx(&pd("angle", 0.0, 360.0));
        assert_eq!(angle.unit, "°");
        assert_eq!(angle.text(90.0), "90°");

        let fine = ParamRange::ofx(&pd("mix", 0.0, 1.0));
        assert_eq!((fine.unit, fine.decimals), ("", 2));
        assert_eq!(fine.text(0.5), "0.50");
    }

    #[test]
    fn spatial_socket_labels_match_ofx_panels() {
        let xf = NodeKind::Transform {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            rotation: 0.0,
        };
        assert_eq!(socket_display_label(Some(&xf), "x"), "Position X");
        assert_eq!(socket_display_label(Some(&xf), "y"), "Position Y");
        assert_eq!(socket_display_label(Some(&xf), "scale"), "Scale");
        assert_eq!(socket_display_label(Some(&xf), "rotation"), "Rotation");
        let tile = NodeKind::Tile {
            repeat_x: 2.0,
            repeat_y: 2.0,
        };
        assert_eq!(socket_display_label(Some(&tile), "repeat_x"), "Tiles X");
        assert_eq!(socket_display_label(Some(&tile), "repeat_y"), "Tiles Y");
        let fc = NodeKind::FloatCurve {
            points: project::modifier::default_float_curve_points(),
            factor: 1.0,
            value: 1.0,
        };
        assert_eq!(socket_display_label(Some(&fc), "factor"), "Factor");
        assert_eq!(socket_display_label(Some(&fc), "value"), "Value");
    }
}
