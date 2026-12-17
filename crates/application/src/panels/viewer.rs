// Split from panels.rs (Phase 3): shared helpers stay in mod.rs.
use super::*;
use crate::state::{EditorState, EditorTool};
use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex, Positioner, StyledExt, TestSupportExt};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::ActiveTheme;
use project::{BlendMode, Color, LayerSource, ShapeType, Vec2};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

// --- 2. Composition Viewer Panel ---

pub type CompositionPanel = CompositionViewerPanel;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewerContextMenuTarget {
    Canvas,
    Layer(String),
}

/// Snapshot supplier for gizmo drag-start math (Rc-shared handles).
type GizmoLayerSnap = Rc<dyn Fn(&mut App) -> Option<compositor::EvaluatedLayer>>;

/// Cached per-layer raster for the viewport (app-side: it holds a
/// GPUI RenderImage, so the raster crate stays GPUI-free).
#[derive(Clone)]
pub struct RasterEntry {
    pub key: u64,
    pub bgra: std::sync::Arc<Vec<u8>>,
    pub render_image: Option<std::sync::Arc<gpui::RenderImage>>,
    pub w: u32,
    pub h: u32,
    pub avg: Color,
    pub empty: bool,
}

pub struct CompositionViewerPanel {
    focus_handle: FocusHandle,
    state: Entity<EditorState>,
    _subscription: Subscription,
    pub context_menu: Option<ViewerContextMenuTarget>,
    /// Window-space cursor position for the context menu (cursor-anchored).
    pub menu_pos: Option<Point<Pixels>>,
    pub is_dragging_canvas: bool,
    pub last_canvas_mouse: Option<(f32, f32)>,
    /// True when the current left-press began on a layer body (set by the
    /// layer shell, read by the canvas frame): only then may the Move /
    /// Rotate tools start a canvas drag. Prevents empty-space clicks from
    /// nudging the selection.
    pub down_on_layer: bool,
    /// Window-space position of an empty-canvas press (click = deselect).
    pub empty_down: Option<(f32, f32)>,
    /// Measured canvas-wrap size in window px (responsive fit).
    pub viewport_px: Option<(f32, f32)>,
    /// Measured canvas-wrap origin in window px (for cursor mapping).
    pub viewport_origin: Option<(f32, f32)>,
    /// Measured canvas-frame origin in window px (exact picking origin).
    pub frame_origin: Option<(f32, f32)>,
    /// Active transform-gizmo drag (rotate / scale / anchor handles).
    pub gizmo_drag: Option<ViewerGizmoDrag>,
    /// Active mask node/handle drag (viewport Path Editor).
    pub mask_drag: Option<MaskDrag>,
    /// Active warp lattice pin drag (viewport warp overlay).
    pub warp_drag: Option<WarpDrag>,
    /// Active corner-pin drag (viewport corner overlay).
    pub corner_drag: Option<CornerDrag>,
    /// Active puppet-pin drag (viewport puppet overlay).
    pub puppet_drag: Option<PuppetDrag>,
    /// Last canvas press for puppet double-click-to-add detection
    /// (time + window px, mirrors the M/MM double-tap in EditorState).
    pub puppet_click: Option<(Instant, f32, f32)>,
    /// Selected mask node index for handle display (viewport Path Editor).
    pub mask_edit_point: Option<usize>,
    /// True once the current mask drag moved (click without drag cycles
    /// the node kind instead).
    pub mask_down_moved: bool,
    /// Per-layer CPU raster cache (layer id -> last raster).
    pub raster_cache: HashMap<String, RasterEntry>,
    /// Decoded gpui render images by (layer id, raster key). Pointer
    /// keys are unsafe here (freed Arcs reuse addresses and would serve
    /// stale frames); the content key cannot collide without the raster
    /// itself colliding.
    pub img_cache: HashMap<(String, u64), std::sync::Arc<gpui::RenderImage>>,
    /// Decoded image asset cache (asset id -> RGBA).
    pub asset_cache: HashMap<String, Arc<image::RgbaImage>>,
    /// Probe metadata per video asset (path probe is expensive; once).
    pub video_info: HashMap<String, crate::video::VideoInfo>,
    /// Decoded video frames, keyed (asset id, frame). A small FIFO ring so
    /// scrubbing back lands on already-decoded frames.
    pub video_frames: HashMap<(String, i64), Arc<image::RgbaImage>>,
    pub video_frames_order: std::collections::VecDeque<(String, i64)>,
    /// Decoded image dimensions cache (asset id -> w/h). `image_dimensions`
    /// hits the disk, so without this every viewport render re-reads every
    /// image file — visible as gizmo/effect lag.
    pub img_dims: HashMap<String, (u32, u32)>,
    /// Last fitted canvas size, for cursor mapping before measure.
    pub canvas_px: Option<(f32, f32)>,
    /// Last viewer build time in ms (status bar readout).
    pub last_frame_ms: f32,
    /// Evaluated layer boxes, topmost-first, for deterministic viewport
    /// picking (independent of sibling hit-test order).
    pub pick_boxes: Vec<PickBox>,
    /// Persistent canvas composite buffer reused across renders without re-allocating.
    pub canvas_comp_buf: Option<crate::raster::FloatBuf>,
    /// Cached transparency-checker image ((w, h, image); rebuilt only when
    /// the canvas size changes).
    pub transparency_checker: Option<(u32, u32, std::sync::Arc<gpui::RenderImage>)>,
    /// Fingerprint of the canvas composite (dims + bg + underlying layers).
    pub canvas_comp_fingerprint: Option<u64>,
    /// Viewport zoom factor (e.g. 1.5 for 150%, None for fit-to-view).
    pub zoom_factor: Option<f32>,
    /// Whether transformation gizmos, handles, and path overlays are enabled.
    pub overlays_enabled: bool,
    /// Active shape tool drag in viewport.
    pub shape_drag: Option<ShapeDragState>,
}

/// Evaluated world-space AABB of one layer for viewport picking (comp px).
#[derive(Clone, Debug)]
pub struct PickBox {
    pub id: String,
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub is_adjustment: bool,
}

/// What part of a mask node is being dragged in the Path Editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskDragKind {
    Point,
    InHandle,
    OutHandle,
}

/// Active warp lattice pin drag in the viewport (AE Mesh Warp style).
#[derive(Clone, Debug)]
pub struct WarpDrag {
    pub layer_id: String,
    pub effect_id: String,
    pub pin_index: usize,
    /// Rest position of the pin in layer-local coords (grab-time box).
    pub base: Vec2,
    /// Cursor-minus-tip delta in comp px at grab time.
    pub grab_offset: (f32, f32),
}

/// Active corner-pin drag in the viewport (AE Corner Pin style).
#[derive(Clone, Debug)]
pub struct CornerDrag {
    pub layer_id: String,
    pub effect_id: String,
    /// Corner 0..4 (UL, UR, LR, LL in descriptor order).
    pub corner: usize,
    /// Content origin/size (layer-local) at grab time for unit mapping.
    pub origin: Vec2,
    pub size: Vec2,
    /// Cursor-minus-tip delta in comp px at grab time.
    pub grab_offset: (f32, f32),
}

/// Active puppet-pin drag in the viewport.
#[derive(Clone, Debug)]
pub struct PuppetDrag {
    pub layer_id: String,
    pub effect_id: String,
    pub pin_index: usize,
    /// Rest position of the pin in content coords at grab time.
    pub rest: Vec2,
    /// Content origin (layer-local) at grab time for content mapping.
    pub origin: Vec2,
    /// Cursor-minus-tip delta in comp px at grab time.
    pub grab_offset: (f32, f32),
}

/// Corner-pin param names (x/y pairs, descriptor order) + identity defaults.
const CORNER_PIN_PARAMS: [(&str, &str, f32, f32); 4] = [
    ("ul_x", "ul_y", 0.0, 0.0),
    ("ur_x", "ur_y", 1.0, 0.0),
    ("lr_x", "lr_y", 1.0, 1.0),
    ("ll_x", "ll_y", 0.0, 1.0),
];

/// Active mask node/handle drag in the viewport Path Editor.
#[derive(Clone, Debug)]
pub struct MaskDrag {
    pub layer_id: String,
    pub mask_id: String,
    pub index: usize,
    pub kind: MaskDragKind,
    /// Cursor-minus-dot delta in comp px at grab time. Drags commit the
    /// cursor position, so without this every grab teleports the point by
    /// the within-dot grab error.
    pub grab_offset: (f32, f32),
}

/// Active shape tool drag in viewport.
#[derive(Clone, Debug)]
pub struct ShapeDragState {
    pub start_comp: Vec2,
    pub current_comp: Vec2,
    pub target_layer: Option<String>,
    pub tool: EditorTool,
}

/// Viewport transform-gizmo drag state (After Effects-style direct
/// manipulation: move the body, drag corners/edges to scale, the top
/// handle to rotate about the pivot, the diamond to move the pivot).
#[derive(Clone, Debug)]
pub enum ViewerGizmoDrag {
    Rotate {
        layer_id: String,
        start_rot: f32,
        start_angle: f32,
    },
    Translate {
        layer_id: String,
        start_comp: Vec2,
        start_pos: Vec2,
    },
    Scale {
        layer_id: String,
        uniform: bool,
        use_x: bool,
        use_y: bool,
        start_scale: Vec2,
        start_local: Vec2,
        anchor_local: Vec2,
        start_world_inv: Option<compositor::AffineTransform2D>,
    },
    Anchor {
        layer_id: String,
        start_local: Vec2,
    },
}

impl CompositionViewerPanel {
    pub fn new(state: Entity<EditorState>, cx: &mut Context<Self>) -> Self {
        let _subscription = cx.observe(&state, |_this, _state, cx| {
            cx.notify();
        });
        Self {
            focus_handle: cx.focus_handle(),
            state,
            _subscription,
            context_menu: None,
            menu_pos: None,
            is_dragging_canvas: false,
            last_canvas_mouse: None,
            down_on_layer: false,
            empty_down: None,
            viewport_px: None,
            viewport_origin: None,
            frame_origin: None,
            gizmo_drag: None,
            mask_drag: None,
            warp_drag: None,
            corner_drag: None,
            puppet_drag: None,
            puppet_click: None,
            mask_edit_point: None,
            mask_down_moved: false,
            raster_cache: HashMap::new(),
            img_cache: HashMap::new(),
            asset_cache: HashMap::new(),
            video_info: HashMap::new(),
            video_frames: HashMap::new(),
            video_frames_order: std::collections::VecDeque::new(),
            img_dims: HashMap::new(),
            canvas_px: None,
            last_frame_ms: 0.0,
            pick_boxes: Vec::new(),
            canvas_comp_buf: None,
            transparency_checker: None,
            canvas_comp_fingerprint: None,
            zoom_factor: None,
            overlays_enabled: true,
            shape_drag: None,
        }
    }

    /// Decode the video frame for `layer` at the playhead into the shared
    /// asset cache (and the small FIFO ring). Returns true on success
    /// (false → caller keeps the slate placeholder).
    fn decode_video_layer_frame(
        &mut self,
        layer: &compositor::EvaluatedLayer,
        asset_id: &str,
        path: &std::path::Path,
        comp_fps: f32,
    ) -> bool {
        let info = *self
            .video_info
            .entry(asset_id.to_string())
            .or_insert_with(|| {
                crate::video::probe_video(path).unwrap_or(crate::video::VideoInfo {
                    width: 1920,
                    height: 1080,
                    fps: comp_fps.max(1.0),
                    frames: 0,
                })
            });
        // Source frame from time since the layer's in-point, mapped through
        // the footage's own rate; negative scrubs pin to frame 0.
        let secs = layer.time_offset_seconds.max(0.0);
        let vframe = (secs * info.fps.max(1e-3) as f64).floor() as i64;
        let vframe = if info.frames > 0 {
            vframe.clamp(0, info.frames - 1)
        } else {
            vframe.max(0)
        };
        let arc = match self.video_frames.get(&(asset_id.to_string(), vframe)) {
            Some(hit) => hit.clone(),
            None => match crate::video::decode_video_frame_at(path, vframe, &info) {
                Some(img) => {
                    let arc = std::sync::Arc::new(img);
                    self.video_frames
                        .insert((asset_id.to_string(), vframe), arc.clone());
                    self.video_frames_order
                        .push_back((asset_id.to_string(), vframe));
                    while self.video_frames.len() > 16 {
                        match self.video_frames_order.pop_front() {
                            Some(oldest) => {
                                self.video_frames.remove(&oldest);
                            }
                            None => break,
                        }
                    }
                    arc
                }
                None => return false,
            },
        };
        self.asset_cache.insert(asset_id.to_string(), arc);
        true
    }

    pub fn open_context_menu(&mut self, target: ViewerContextMenuTarget, pos: Point<Pixels>) {
        self.context_menu = Some(target);
        self.menu_pos = Some(pos);
    }

    pub fn close_context_menu(&mut self) {
        self.context_menu = None;
        self.menu_pos = None;
    }

    /// Topmost layer id whose evaluated box contains comp-space `(x, y)`.
    /// Prioritizes content layers first so users can directly click and drag
    /// layers positioned beneath an adjustment layer.
    pub fn pick_top_at(&self, x: f32, y: f32) -> Option<String> {
        self.pick_boxes
            .iter()
            .find(|b| {
                !b.is_adjustment && x >= b.min_x && x <= b.max_x && y >= b.min_y && y <= b.max_y
            })
            .or_else(|| {
                self.pick_boxes
                    .iter()
                    .find(|b| x >= b.min_x && x <= b.max_x && y >= b.min_y && y <= b.max_y)
            })
            .map(|b| b.id.clone())
    }

    /// Puppet double-click-to-add for a canvas press at comp coords
    /// (`curr` = window px for the double-click window). Drops a pin on
    /// the picked layer's first enabled Puppet effect and returns true
    /// (caller skips drag start). Separated from the event closure so
    /// tests can drive placement without synthetic canvas presses.
    pub fn puppet_double_click_at(
        &mut self,
        comp_x: f32,
        comp_y: f32,
        curr_x: f32,
        curr_y: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        let picked = match self.pick_top_at(comp_x, comp_y) {
            Some(p) => p,
            None => return false,
        };
        let now = Instant::now();
        let is_double = self.puppet_click.is_some_and(|(t, px, py)| {
            now.duration_since(t).as_millis() < 400
                && (curr_x - px).abs() + (curr_y - py).abs() < 16.0
        });
        // (Re)arm first so triple-clicks keep placing.
        self.puppet_click = Some((now, curr_x, curr_y));
        if !is_double {
            cx.notify();
            return false;
        }
        let target = self.state.read(cx).active_composition().and_then(|c| {
            c.get_layer(&picked).and_then(|l| {
                l.effects
                    .iter()
                    .find(|e| {
                        e.enabled && matches!(&e.effect_type, project::EffectType::Puppet { .. })
                    })
                    .map(|e| (l.id.clone(), e.id.clone(), l.source.clone()))
            })
        });
        let Some((lid, eid, source)) = target else {
            return false;
        };
        let loc = match self
            .state
            .read(cx)
            .comp_to_layer_local(&picked, Vec2::new(comp_x, comp_y))
        {
            Some(v) => v,
            None => return false,
        };
        let origin = crate::raster::layer_content_origin(&source);
        self.state.update(cx, |s, cx| {
            let ok = s
                .add_puppet_pin(&lid, &eid, loc.x - origin.x, loc.y - origin.y)
                .is_ok();
            cx.notify();
            ok
        })
    }

    pub fn standalone(cx: &mut Context<Self>) -> Self {
        let state = cx.new(|_| EditorState::new());
        Self::new(state, cx)
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn state(&self) -> &Entity<EditorState> {
        &self.state
    }
}

impl EventEmitter<PanelEvent> for CompositionViewerPanel {}

impl Focusable for CompositionViewerPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CompositionViewerPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_t0 = std::time::Instant::now();
        let state = self.state.read(cx);
        let comp_opt = state.active_composition();
        let eval_stack = state.evaluate_current_frame().ok();

        let comp_name = comp_opt
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "No Comp".to_string());
        let comp_res = comp_opt
            .map(|c| format!("{} x {} (1.00)", c.width, c.height))
            .unwrap_or_default();
        let comp_fps = comp_opt
            .map(|c| format!("{:.2} fps", c.frame_rate))
            .unwrap_or_default();
        let _current_tc = format!("{}", state.clock.timecode());
        let current_frame = state.clock.current_frame();

        let bg_color = comp_opt
            .map(|c| Rgba {
                r: c.background_color.r,
                g: c.background_color.g,
                b: c.background_color.b,
                a: c.background_color.a,
            })
            .unwrap_or(Rgba {
                r: 0.07,
                g: 0.07,
                b: 0.08,
                a: 1.0,
            });

        // Responsive canvas: fit the composition into the measured wrap
        // box with a uniform scale (aspect preserved — no stretch on
        // portrait/square comps), with letterboxing. Falls back to the
        // classic 512x288 fit before the first measurement lands.
        let comp_w = comp_opt.map(|c| c.width as f32).unwrap_or(1920.0);
        let comp_h = comp_opt.map(|c| c.height as f32).unwrap_or(1080.0);
        let (avail_w, avail_h) = self.viewport_px.unwrap_or((512.0, 288.0));
        let fit = ((avail_w - 32.0) / comp_w)
            .min((avail_h - 32.0) / comp_h)
            .clamp(0.05, 4.0);
        let zoom = self.zoom_factor.unwrap_or(1.0);
        let current_scale = (fit * zoom).clamp(0.01, 10.0);
        let canvas_w = (comp_w * current_scale).max(2.0);
        let canvas_h = (comp_h * current_scale).max(2.0);
        // Uniform canvas scale (comp px -> canvas px).
        let scale_x = current_scale;
        let scale_y = current_scale;
        self.canvas_px = Some((canvas_w, canvas_h));
        let frame_org = frame_origin_or_center(
            self.frame_origin,
            self.viewport_px,
            self.viewport_origin,
            self.canvas_px,
        );

        // Render evaluated layers in painter's composite order
        let (rendered_layers, gizmo_els): (Vec<AnyElement>, Vec<AnyElement>) = match eval_stack
            .as_ref()
        {
            Some(stack) => {
                let mut elements = Vec::new();
                // Transform-gizmo overlays live in canvas space (NOT inside
                // layer shells, whose local origin would misplace them).
                let mut gizmo_els: Vec<AnyElement> = Vec::new();
                let mut full_frame_backdrop =
                    Color::rgba(bg_color.r, bg_color.g, bg_color.b, bg_color.a);
                let mut rendered_regions: Vec<(f32, f32, f32, f32, Color)> = Vec::new();
                let mut pick_list: Vec<PickBox> = Vec::new();

                let needs_canvas_comp = stack.render_layers().iter().any(|l| {
                    matches!(&l.source, LayerSource::Adjustment)
                        || l.blend_mode != BlendMode::Normal
                });
                let cw = canvas_w.ceil().max(1.0) as u32;
                let ch = canvas_h.ceil().max(1.0) as u32;
                let bg_p = crate::raster::Px::from_color(full_frame_backdrop);
                let mut canvas_comp = if needs_canvas_comp {
                    let comp = match self.canvas_comp_buf.take() {
                        Some(mut buf) if buf.w == cw && buf.h == ch => {
                            for px in buf.px.iter_mut() {
                                *px = bg_p;
                            }
                            buf
                        }
                        _ => {
                            let mut buf = crate::raster::FloatBuf::clear(cw, ch);
                            for px in buf.px.iter_mut() {
                                *px = bg_p;
                            }
                            buf
                        }
                    };
                    Some(comp)
                } else {
                    None
                };

                let mut h_underlying = std::collections::hash_map::DefaultHasher::new();
                use std::hash::{Hash, Hasher};
                bg_color.r.to_bits().hash(&mut h_underlying);
                bg_color.g.to_bits().hash(&mut h_underlying);
                bg_color.b.to_bits().hash(&mut h_underlying);
                canvas_w.to_bits().hash(&mut h_underlying);
                canvas_h.to_bits().hash(&mut h_underlying);

                for layer in stack.render_layers() {
                    let is_adjustment = matches!(&layer.source, LayerSource::Adjustment);

                    // Base content dims mirror the rasterizer estimate so
                    // pivots, bounds, and pixels stay consistent.
                    let (base_w, base_h) = match &layer.source {
                        LayerSource::Solid { width, height, .. } => (*width as f32, *height as f32),
                        LayerSource::Image { asset_id } => {
                            if let Some(asset) = state.project.get_asset(asset_id) {
                                // Cached: image_dimensions hits the disk, and
                                // this runs for every image layer per render.
                                let (dim_w, dim_h) = match self.img_dims.get(asset_id) {
                                    Some(&d) => d,
                                    None => {
                                        let d = image::image_dimensions(&asset.path)
                                            .unwrap_or((1920, 1080));
                                        self.img_dims.insert(asset_id.clone(), d);
                                        d
                                    }
                                };
                                (dim_w as f32, dim_h as f32)
                            } else {
                                (400.0, 300.0)
                            }
                        }
                        LayerSource::Video { asset_id, .. } => {
                            match state.project.get_asset(asset_id) {
                                Some(asset) => {
                                    let path = asset.path.clone();
                                    let info = *self
                                        .video_info
                                        .entry(asset_id.clone())
                                        .or_insert_with(|| {
                                            crate::video::probe_video(&path).unwrap_or(
                                                crate::video::VideoInfo {
                                                    width: 1920,
                                                    height: 1080,
                                                    fps: 30.0, // unknown: dims don't need it
                                                    frames: 0,
                                                },
                                            )
                                        });
                                    let (w, h) = crate::video::scaled_video_dims(&info);
                                    (w as f32, h as f32)
                                }
                                None => (1920.0, 1080.0),
                            }
                        }
                        LayerSource::Text {
                            font_size,
                            text,
                            text_path,
                            ..
                        } => {
                            if let Some(path) = text_path {
                                if let Some((mn, mx)) = path.bounds() {
                                    let pad = font_size.value * 1.5 + 16.0;
                                    let x0 = mn.x.min(0.0) - pad;
                                    let y0 = mn.y.min(0.0) - pad;
                                    let x1 = mx.x.max(0.0) + pad;
                                    let y1 = mx.y.max(0.0) + pad;
                                    ((x1 - x0).max(64.0), (y1 - y0).max(64.0))
                                } else {
                                    (400.0, 100.0)
                                }
                            } else {
                                let len = text.value.chars().count().max(1) as f32;
                                let fs = font_size.value;
                                let estimated_w = (len * fs * 0.6 + 40.0).max(100.0);
                                let estimated_h = (fs * 1.4 + 20.0).max(40.0);
                                (estimated_w, estimated_h)
                            }
                        }
                        LayerSource::Shape { shape_type } => match shape_type {
                            ShapeType::Rectangle {
                                width,
                                height,
                                stroke_width,
                                stroke_position,
                                ..
                            } => {
                                // Mirrors layer_base_dims (outer strokes grow
                                // the box so outlines are never clipped).
                                let pad = crate::raster::shapes::StrokePosition::from_str(
                                    stroke_position,
                                )
                                .pad(stroke_width.value);
                                (width.value + 2.0 * pad, height.value + 2.0 * pad)
                            }
                            ShapeType::Ellipse {
                                radius_x,
                                radius_y,
                                stroke_width,
                                stroke_position,
                                ..
                            } => {
                                let pad = crate::raster::shapes::StrokePosition::from_str(
                                    stroke_position,
                                )
                                .pad(stroke_width.value);
                                (
                                    radius_x.value * 2.0 + 2.0 * pad,
                                    radius_y.value * 2.0 + 2.0 * pad,
                                )
                            }
                            ShapeType::Path { path_data, .. } => {
                                // Frame-aware size (see `Path::frame`): pen
                                // paths live in arbitrary local coords.
                                let (_, w, h) = crate::raster::layer::path_frame_padded(
                                    path_data,
                                    crate::raster::layer::shape_outer_pad(&layer.source),
                                );
                                (w, h)
                            }
                        },
                        LayerSource::Adjustment => (comp_w, comp_h),
                        _ => (400.0, 300.0),
                    };

                    // World box from the shared origin-aware local content
                    // box (same helper as the rasterizer and gizmo, so
                    // pixels, hit areas and handles always agree).
                    let local_box = crate::raster::layer_local_box(layer, base_w, base_h);
                    let render_box = crate::raster::layer_render_box(layer, base_w, base_h);
                    let bbox = layer.local_to_world_bbox(&local_box);
                    let render_bbox = layer.local_to_world_bbox(&render_box);
                    let l_x = (render_bbox.min.x + comp_w / 2.0) * scale_x;
                    let l_y = (render_bbox.min.y + comp_h / 2.0) * scale_y;
                    let l_w = ((render_bbox.max.x - render_bbox.min.x) * scale_x).max(2.0);
                    let l_h = ((render_bbox.max.y - render_bbox.min.y) * scale_y).max(2.0);
                    let is_selected = state.selected_layer_id.as_deref() == Some(&layer.id);

                    // Null control layers: no pixmap — draw the chosen
                    // Resolve-style gizmo (arrow / target crosshair /
                    // bounding diamond) in canvas space for EVERY null so
                    // it stays clickable, dimmed when unselected. Shape
                    // points run through the world matrix (rotation follows
                    // parenting) at a fixed screen size; the center dot
                    // grabs a canvas move-drag.
                    if let LayerSource::Null { gizmo, color } = &layer.source {
                        let null_panel = cx.entity().clone();
                        let null_state = self.state.clone();
                        let null_lid = layer.id.clone();
                        let null_sel = is_selected;
                        let n_fit = scale_x;
                        let n_cw = comp_w;
                        let n_ch = comp_h;
                        let n_frame = frame_org;
                        let n_start_pos = layer.transform.position;
                        let origin = layer.local_to_world_point(project::Vec2::ZERO);
                        let x_axis = layer.local_to_world_point(project::Vec2::new(1.0, 0.0));
                        let mut dx = x_axis.x - origin.x;
                        let mut dy = x_axis.y - origin.y;
                        let len = (dx * dx + dy * dy).sqrt().max(1e-6);
                        dx /= len;
                        dy /= len;
                        // Fixed screen size back in comp units.
                        let s = 16.0 / n_fit.max(1e-6);
                        // World-space offsets mapped straight to canvas px.
                        let c2s = |ox: f32, oy: f32| {
                            let wx = origin.x + dx * ox - dy * oy;
                            let wy = origin.y + dy * ox + dx * oy;
                            ((wx + n_cw / 2.0) * n_fit, (wy + n_ch / 2.0) * n_fit)
                        };
                        let (ccx, ccy) = c2s(0.0, 0.0);
                        // Rotate handle rides the ring of the Rotate gizmo.
                        let (rcx, rcy) = c2s(s, 0.0);
                        let accent = ae::white();
                        let white = Rgba {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 1.0,
                        };
                        let rot_state = null_state.clone();
                        let rot_panel = null_panel.clone();
                        let lid_rot = null_lid.clone();
                        let (r_frame, r_fit, r_cw, r_ch) = (n_frame, n_fit, n_cw, n_ch);
                        // Custom gizmo tint: full strength when selected,
                        // slightly dimmed when not.
                        let gcol = Rgba {
                            r: color.r,
                            g: color.g,
                            b: color.b,
                            a: if null_sel { 1.0 } else { 0.85 },
                        };
                        let pt = |ox: f32, oy: f32| {
                            let (x, y) = c2s(ox, oy);
                            gpui::point(gpui::px(x), gpui::px(y))
                        };
                        let mut curves: Vec<OverlayCurve> = Vec::new();
                        match gizmo {
                            project::NullGizmo::Arrow => {
                                curves.push(OverlayCurve {
                                    points: vec![pt(-s, 0.0), pt(s * 0.55, 0.0)],
                                    color: gcol,
                                    thickness: 2.0,
                                });
                                curves.push(OverlayCurve {
                                    points: vec![
                                        pt(s * 0.55, -s * 0.35),
                                        pt(s, 0.0),
                                        pt(s * 0.55, s * 0.35),
                                    ],
                                    color: gcol,
                                    thickness: 2.0,
                                });
                            }
                            project::NullGizmo::Target => {
                                curves.push(OverlayCurve {
                                    points: vec![pt(-s, 0.0), pt(-s * 0.25, 0.0)],
                                    color: gcol,
                                    thickness: 2.0,
                                });
                                curves.push(OverlayCurve {
                                    points: vec![pt(s * 0.25, 0.0), pt(s, 0.0)],
                                    color: gcol,
                                    thickness: 2.0,
                                });
                                curves.push(OverlayCurve {
                                    points: vec![pt(0.0, -s), pt(0.0, -s * 0.25)],
                                    color: gcol,
                                    thickness: 2.0,
                                });
                                curves.push(OverlayCurve {
                                    points: vec![pt(0.0, s * 0.25), pt(0.0, s)],
                                    color: gcol,
                                    thickness: 2.0,
                                });
                            }
                            project::NullGizmo::Diamond => {
                                curves.push(OverlayCurve {
                                    points: vec![
                                        pt(s, 0.0),
                                        pt(0.0, s),
                                        pt(-s, 0.0),
                                        pt(0.0, -s),
                                        pt(s, 0.0),
                                    ],
                                    color: gcol,
                                    thickness: 2.0,
                                });
                            }
                            project::NullGizmo::Rotate => {
                                // Rotation-only control: a circle; its
                                // handle dot (below) rides the ring and
                                // dragging spins the null.
                                const SEGS: usize = 36;
                                let mut pts = Vec::with_capacity(SEGS + 1);
                                for i in 0..=SEGS {
                                    let a = i as f32 * std::f32::consts::TAU / SEGS as f32;
                                    pts.push(pt(a.sin() * s, -a.cos() * s));
                                }
                                curves.push(OverlayCurve {
                                    points: pts,
                                    color: gcol,
                                    thickness: 2.0,
                                });
                            }
                        }
                        // Rotate handle: Only the Rotate gizmo carries it,
                        // rendered for the selected null.
                        let rot_handle: Option<AnyElement> = if null_sel
                            && matches!(gizmo, project::NullGizmo::Rotate)
                        {
                            Some(
                                gizmo_dot(
                                    format!("null_rotate_{null_lid}"),
                                    rcx,
                                    rcy,
                                    14.0,
                                    accent,
                                    white,
                                    true,
                                )
                                .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                                    let (mx, my) =
                                        (event.position.x / px(1.0), event.position.y / px(1.0));
                                    rot_state.update(cx, |s, cx| {
                                        s.checkpoint();
                                        s.select_layer(Some(lid_rot.clone()));
                                        s.preview_fast = true;
                                        cx.notify();
                                    });
                                    let (cmx, cmy) =
                                        gizmo_to_comp(mx, my, r_frame, r_fit, r_cw, r_ch);
                                    let lay = rot_state
                                        .read(cx)
                                        .evaluate_current_frame()
                                        .ok()
                                        .and_then(|stack| stack.get_layer(&lid_rot).cloned());
                                    if let Some(lay) = lay {
                                        let aw =
                                            lay.local_to_world_point(lay.transform.anchor_point);
                                        let ang = (cmy - aw.y).atan2(cmx - aw.x);
                                        let rot = lay.transform.rotation;
                                        rot_panel.update(cx, |this, cx| {
                                            this.gizmo_drag = Some(ViewerGizmoDrag::Rotate {
                                                layer_id: lid_rot.clone(),
                                                start_rot: rot,
                                                start_angle: ang,
                                            });
                                            cx.notify();
                                        });
                                    }
                                })
                                .test_support()
                                .into_any_element(),
                            )
                        } else {
                            None
                        };
                        gizmo_els.push(
                            div()
                                .id(SharedString::from(format!("null_gizmo_{}", null_lid)))
                                .test_support()
                                .absolute()
                                .size_full()
                                .child(
                                    gpui::canvas(
                                        move |_bounds, _window, _cx| {},
                                        move |bounds, _, window, _cx| {
                                            let ox = bounds.origin.x;
                                            let oy = bounds.origin.y;
                                            for curve in &curves {
                                                if curve.points.len() >= 2 {
                                                    let shifted: Vec<gpui::Point<gpui::Pixels>> =
                                                        curve
                                                            .points
                                                            .iter()
                                                            .map(|p| {
                                                                gpui::point(p.x + ox, p.y + oy)
                                                            })
                                                            .collect();
                                                    let mut path = gpui::Path::new(shifted[0]);
                                                    for seg in shifted.windows(2) {
                                                        draw_line_segment(
                                                            &mut path,
                                                            seg[0],
                                                            seg[1],
                                                            curve.thickness,
                                                        )
                                                    }
                                                    window.paint_path(path, curve.color);
                                                }
                                            }
                                        },
                                    )
                                    .absolute()
                                    .size_full(),
                                )
                                .child(
                                    gizmo_dot(
                                        format!("null_grab_{null_lid}"),
                                        ccx,
                                        ccy,
                                        22.0,
                                        Rgba {
                                            r: 1.0,
                                            g: 1.0,
                                            b: 1.0,
                                            a: if null_sel { 0.25 } else { 0.08 },
                                        },
                                        gcol,
                                        true,
                                    )
                                    .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                                        let (mx, my) = (
                                            event.position.x / px(1.0),
                                            event.position.y / px(1.0),
                                        );
                                        let (cmx, cmy) =
                                            gizmo_to_comp(mx, my, n_frame, n_fit, n_cw, n_ch);
                                        let lid_t = null_lid.clone();
                                        let start_pos = n_start_pos;
                                        null_state.update(cx, |s, cx| {
                                            // Gesture start: checkpoint, select, preview-fast.
                                            s.checkpoint();
                                            s.select_layer(Some(lid_t.clone()));
                                            s.preview_fast = true;
                                            cx.notify();
                                        });
                                        null_panel.update(cx, |this, cx| {
                                            // Transform-gizmo drags win over canvas
                                            // drags and ignore the active tool.
                                            this.gizmo_drag = Some(ViewerGizmoDrag::Translate {
                                                layer_id: lid_t,
                                                start_comp: Vec2::new(cmx, cmy),
                                                start_pos,
                                            });
                                            cx.notify();
                                        });
                                    })
                                    .into_any_element(),
                                )
                                .children(rot_handle)
                                .into_any_element(),
                        );
                        continue;
                    }

                    // Sample backdrop for this layer from the composition background
                    // and all intersecting underlying layers rendered so far.
                    let mut sampled_backdrop = full_frame_backdrop;
                    for (rx1, ry1, rx2, ry2, rcol) in &rendered_regions {
                        if render_bbox.min.x < *rx2
                            && render_bbox.max.x > *rx1
                            && render_bbox.min.y < *ry2
                            && render_bbox.max.y > *ry1
                        {
                            sampled_backdrop = BlendMode::Normal.composite(sampled_backdrop, *rcol);
                        }
                    }

                    // CPU raster viewport: each layer becomes an AABB-sized
                    // true-color pixmap (rotation, spatial effects, and text
                    // all resolve per-pixel), shown through `gpui::img`.
                    // Adjustment layers render nothing themselves; their
                    // effects fold into the layers beneath via the shared
                    // adjustment stack inside the rasterizer.
                    let comp_fps = comp_opt.map(|c| c.frame_rate as f32).unwrap_or(30.0);
                    let time_s = current_frame as f32 / comp_fps.max(1.0);
                    let duration_s = comp_opt.map(|c| c.duration_seconds() as f32).unwrap_or(0.0);
                    // Interactive dragging gestures preview fast; degraded-res
                    // playback also takes the cheap shader/mask paths and
                    // restores full per-pixel quality on pause (cache key
                    // covers the quality flag).
                    // Raster output size = AABB box, capped for speed up to 2048 (Full HD).
                    // Halved during fast dragging gestures, degraded playback,
                    // and per the View > Preview Quality preference when set.
                    // The cache key covers size + quality flag.
                    let qdiv = state.preview_divisor().max(1);
                    let fast_gesture = state.preview_fast || (state.is_playing && qdiv > 1);
                    let (rw, rh) = (
                        ((l_w / qdiv as f32).ceil().max(1.0) as u32).min(2048),
                        ((l_h / qdiv as f32).ceil().max(1.0) as u32).min(2048),
                    );
                    // Decode footage into the shared cache. Images are static;
                    // video frames depend on the playhead position.
                    match &layer.source {
                        LayerSource::Image { asset_id } => {
                            if let Some(asset) = state.project.get_asset(asset_id) {
                                let path = asset.path.clone();
                                crate::raster::decoded_asset(
                                    &mut self.asset_cache,
                                    asset_id,
                                    &path,
                                );
                            }
                        }
                        LayerSource::Video { asset_id, .. } => {
                            if let Some(asset) = state.project.get_asset(asset_id) {
                                let path = asset.path.clone();
                                self.decode_video_layer_frame(layer, asset_id, &path, comp_fps);
                            }
                        }
                        _ => {}
                    }
                    let backdrop_hash = if is_adjustment || layer.blend_mode != BlendMode::Normal {
                        h_underlying.finish()
                    } else {
                        0u64
                    };

                    let cache_key = crate::raster::layer_cache_key(
                        layer,
                        current_frame,
                        rw,
                        rh,
                        fast_gesture,
                        backdrop_hash,
                    );
                    let cacheable = true;
                    let entry = match self.raster_cache.get(&layer.id) {
                        Some(e) if cacheable && e.key == cache_key && e.w == rw && e.h == rh => {
                            e.clone()
                        }
                        _ => {
                            let backdrop_buf =
                                if is_adjustment || layer.blend_mode != BlendMode::Normal {
                                    if let Some(ref comp_buf) = canvas_comp {
                                        let mut b_slice = crate::raster::FloatBuf::clear(rw, rh);
                                        for by in 0..rh {
                                            let v = (by as f32 + 0.5) / rh as f32;
                                            let cy = l_y + v * l_h;
                                            for bx in 0..rw {
                                                let u = (bx as f32 + 0.5) / rw as f32;
                                                let cx = l_x + u * l_w;
                                                let p = comp_buf.sample(cx, cy);
                                                b_slice.put(bx as i32, by as i32, p);
                                            }
                                        }
                                        Some(b_slice)
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                };

                            let (buf, avg, empty) =
                                crate::raster::rasterize_layer(crate::raster::RasterizeLayerArgs {
                                    layer: layer,
                                    base_w: base_w,
                                    base_h: base_h,
                                    out_w: rw,
                                    out_h: rh,
                                    comp_w: comp_w,
                                    comp_h: comp_h,
                                    backdrop: sampled_backdrop,
                                    backdrop_buf: backdrop_buf.as_ref(),
                                    time_s: time_s,
                                    frame: current_frame,
                                    playing: fast_gesture,
                                    duration_s: duration_s,
                                    assets: &self.asset_cache,
                                    stack: eval_stack.as_ref(),
                                });
                            let bgra_vec = buf.to_bgra8();
                            let render_image = if !empty && rw > 0 && rh > 0 {
                                let frame = image::Frame::new(
                                    image::RgbaImage::from_raw(rw, rh, bgra_vec.clone())
                                        .unwrap_or_else(|| image::RgbaImage::new(rw, rh)),
                                );
                                Some(std::sync::Arc::new(gpui::RenderImage::new(vec![frame])))
                            } else {
                                None
                            };
                            let bgra = std::sync::Arc::new(bgra_vec);
                            let e = RasterEntry {
                                key: cache_key,
                                bgra,
                                render_image,
                                w: rw,
                                h: rh,
                                avg,
                                empty,
                            };
                            self.raster_cache.insert(layer.id.clone(), e.clone());
                            // Bound memory: retain active & selected layers rather than wiping everything
                            if self.raster_cache.len() > 64 {
                                self.raster_cache.retain(|id, _| {
                                    id == &layer.id
                                        || state.selected_layer_id.as_deref() == Some(id)
                                });
                            }
                            e
                        }
                    };

                    // Blit layer pixels into canvas_comp for subsequent overlying layers.
                    if let Some(ref mut comp_buf) = canvas_comp {
                        if !entry.empty && rw > 0 && rh > 0 {
                            let cw = comp_buf.w as i32;
                            let ch = comp_buf.h as i32;
                            let min_cx = (l_x.floor() as i32).clamp(0, cw);
                            let max_cx = ((l_x + l_w).ceil() as i32).clamp(0, cw);
                            let min_cy = (l_y.floor() as i32).clamp(0, ch);
                            let max_cy = ((l_y + l_h).ceil() as i32).clamp(0, ch);

                            let bgra = &entry.bgra;
                            let bgra_len = bgra.len();

                            if fast_gesture {
                                // Fast nearest-neighbor blit during interactive dragging gestures
                                for cy in min_cy..max_cy {
                                    let vy = (((cy as f32 + 0.5 - l_y) / l_h) * rh as f32)
                                        .clamp(0.0, (rh - 1) as f32)
                                        as u32;
                                    let row_off = (vy * rw) as usize;
                                    for cx in min_cx..max_cx {
                                        let vx = (((cx as f32 + 0.5 - l_x) / l_w) * rw as f32)
                                            .clamp(0.0, (rw - 1) as f32)
                                            as u32;
                                        let idx = (row_off + vx as usize) * 4;
                                        if idx + 3 < bgra_len {
                                            let a = bgra[idx + 3] as f32 / 255.0;
                                            if a > 0.003 {
                                                let r = bgra[idx + 2] as f32 / 255.0;
                                                let g = bgra[idx + 1] as f32 / 255.0;
                                                let b = bgra[idx] as f32 / 255.0;
                                                let s = crate::raster::Px {
                                                    r: r * a,
                                                    g: g * a,
                                                    b: b * a,
                                                    a,
                                                };
                                                if is_adjustment
                                                    || layer.blend_mode == BlendMode::Normal
                                                {
                                                    let mut d = comp_buf.get(cx, cy);
                                                    d.over(s);
                                                    comp_buf.put(cx, cy, d);
                                                } else {
                                                    comp_buf.put(cx, cy, s);
                                                }
                                            }
                                        }
                                    }
                                }
                            } else {
                                // High-quality 4-tap bilinear blit when idle
                                for cy in min_cy..max_cy {
                                    let v = ((cy as f32 + 0.5 - l_y) / l_h).clamp(0.0, 1.0)
                                        * (rh as f32)
                                        - 0.5;
                                    let vy = v.clamp(0.0, (rh - 1) as f32);
                                    let y0 = vy.floor() as i32;
                                    let y1 = (y0 + 1).min(rh as i32 - 1);
                                    let fy = (vy - y0 as f32).clamp(0.0, 1.0);

                                    for cx in min_cx..max_cx {
                                        let u = ((cx as f32 + 0.5 - l_x) / l_w).clamp(0.0, 1.0)
                                            * (rw as f32)
                                            - 0.5;
                                        let ux = u.clamp(0.0, (rw - 1) as f32);
                                        let x0 = ux.floor() as i32;
                                        let x1 = (x0 + 1).min(rw as i32 - 1);
                                        let fx = (ux - x0 as f32).clamp(0.0, 1.0);

                                        let idx00 = ((y0 as u32 * rw + x0 as u32) * 4) as usize;
                                        let idx10 = ((y0 as u32 * rw + x1 as u32) * 4) as usize;
                                        let idx01 = ((y1 as u32 * rw + x0 as u32) * 4) as usize;
                                        let idx11 = ((y1 as u32 * rw + x1 as u32) * 4) as usize;

                                        if idx11 + 3 < bgra_len {
                                            let a00 = bgra[idx00 + 3] as f32 / 255.0;
                                            let a10 = bgra[idx10 + 3] as f32 / 255.0;
                                            let a01 = bgra[idx01 + 3] as f32 / 255.0;
                                            let a11 = bgra[idx11 + 3] as f32 / 255.0;

                                            let mix = |p: f32, q: f32, r: f32, s: f32| {
                                                p * (1.0 - fx) * (1.0 - fy)
                                                    + q * fx * (1.0 - fy)
                                                    + r * (1.0 - fx) * fy
                                                    + s * fx * fy
                                            };

                                            let a = mix(a00, a10, a01, a11);
                                            if a > 0.003 {
                                                let r = mix(
                                                    bgra[idx00 + 2] as f32 / 255.0,
                                                    bgra[idx10 + 2] as f32 / 255.0,
                                                    bgra[idx01 + 2] as f32 / 255.0,
                                                    bgra[idx11 + 2] as f32 / 255.0,
                                                );
                                                let g = mix(
                                                    bgra[idx00 + 1] as f32 / 255.0,
                                                    bgra[idx10 + 1] as f32 / 255.0,
                                                    bgra[idx01 + 1] as f32 / 255.0,
                                                    bgra[idx11 + 1] as f32 / 255.0,
                                                );
                                                let b = mix(
                                                    bgra[idx00] as f32 / 255.0,
                                                    bgra[idx10] as f32 / 255.0,
                                                    bgra[idx01] as f32 / 255.0,
                                                    bgra[idx11] as f32 / 255.0,
                                                );

                                                let s = crate::raster::Px {
                                                    r: r * a,
                                                    g: g * a,
                                                    b: b * a,
                                                    a,
                                                };
                                                if is_adjustment
                                                    || layer.blend_mode == BlendMode::Normal
                                                {
                                                    let mut d = comp_buf.get(cx, cy);
                                                    d.over(s);
                                                    comp_buf.put(cx, cy, d);
                                                } else {
                                                    comp_buf.put(cx, cy, s);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Feed layer transform and cache key into underlying hash for overlying layers
                    cache_key.hash(&mut h_underlying);
                    if is_adjustment || layer.blend_mode != BlendMode::Normal {
                        l_x.to_bits().hash(&mut h_underlying);
                        l_y.to_bits().hash(&mut h_underlying);
                    }
                    l_w.to_bits().hash(&mut h_underlying);
                    l_h.to_bits().hash(&mut h_underlying);
                    let recorded_color = if entry.empty {
                        sampled_backdrop
                    } else {
                        entry.avg
                    };

                    rendered_regions.push((
                        render_bbox.min.x,
                        render_bbox.min.y,
                        render_bbox.max.x,
                        render_bbox.max.y,
                        recorded_color,
                    ));
                    pick_list.push(PickBox {
                        id: layer.id.clone(),
                        min_x: bbox.min.x,
                        min_y: bbox.min.y,
                        max_x: bbox.max.x,
                        max_y: bbox.max.y,
                        is_adjustment,
                    });

                    let covers_canvas = bbox.min.x <= -comp_w / 2.0
                        && bbox.min.y <= -comp_h / 2.0
                        && bbox.max.x >= comp_w / 2.0
                        && bbox.max.y >= comp_h / 2.0;
                    if covers_canvas {
                        full_frame_backdrop = recorded_color;
                    }

                    let p_drag_layer = cx.entity().clone();
                    let sel_state = self.state.clone();
                    let lid = layer.id.clone();

                    let p_menu = cx.entity().clone();
                    let lid_menu = layer.id.clone();
                    // Transparent hit shell: the CPU raster draws the pixels
                    // (child img); the shell keeps AABB position, selection,
                    // and mouse interaction.
                    let mut layer_el = div()
                        .id(ElementId::Name(format!("canvas_layer_{}", layer.id).into()))
                        .test_support()
                        .absolute()
                        .left(px(l_x))
                        .top(px(l_y))
                        .w(px(l_w))
                        .h(px(l_h))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            // If a mask/gizmo/effect drag, or active mask edit is in progress,
                            // or tool is Pen/Shape, NEVER switch the selection to an
                            // underlying layer! (Effect dots near a box edge can land
                            // just outside their own layer's box on float dust.)
                            let skip = p_drag_layer.read(cx).mask_drag.is_some()
                                || p_drag_layer.read(cx).gizmo_drag.is_some()
                                || p_drag_layer.read(cx).warp_drag.is_some()
                                || p_drag_layer.read(cx).corner_drag.is_some()
                                || p_drag_layer.read(cx).puppet_drag.is_some()
                                || p_drag_layer.read(cx).mask_edit_point.is_some()
                                || sel_state.read(cx).active_tool == EditorTool::Pen
                                || sel_state.read(cx).active_tool.is_shape_tool()
                                || sel_state.read(cx).active_mask_edit.is_some();
                            if skip {
                                return;
                            }
                            // Mark press-on-layer FIRST (bubbles to the
                            // canvas frame, which gates drag start on it).
                            // Drag state itself starts there so empty-space
                            // presses never move the selection.
                            p_drag_layer.update(cx, |this, _cx| {
                                this.down_on_layer = true;
                                this.empty_down = None;
                            });
                            sel_state.update(cx, |s, cx| {
                                s.select_layer(Some(lid.clone()));
                                cx.notify();
                            });
                        })
                        .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                            let pos = event.position;
                            p_menu.update(cx, |this, cx| {
                                this.open_context_menu(
                                    ViewerContextMenuTarget::Layer(lid_menu.clone()),
                                    pos,
                                );
                                cx.notify();
                            });
                        });

                    // Raster pixels (CPU compositor output for this layer).
                    // Decoded render images are cached per unique payload
                    // and built straight from BGRA bytes: no PNG encode,
                    // no content hashing, no async decode pop-in — the
                    // synchronous `Render` path presents the same tick.
                    if !entry.empty {
                        if let Some(im) = &entry.render_image {
                            layer_el = layer_el.child(gpui::img(im.clone()).w(px(l_w)).h(px(l_h)));
                        }
                    }

                    if is_adjustment {
                        // After Effects behavior: an adjustment layer draws no
                        // pixels of its own — its effects post-process the
                        // composite beneath it (see the rasterizer). Render
                        // only the dashed extent outline plus a status label.
                        let adj_fx_count = layer.effects.iter().filter(|e| e.enabled).count();
                        let adj_label = if adj_fx_count == 0 {
                            format!("Adj: {} (no FX — affects below)", layer.name)
                        } else {
                            format!(
                                "Adj: {} ({} FX → {} layer{} below)",
                                layer.name,
                                adj_fx_count,
                                stack
                                    .render_list
                                    .iter()
                                    .position(|id| id == &layer.id)
                                    .unwrap_or(0),
                                if stack
                                    .render_list
                                    .iter()
                                    .position(|id| id == &layer.id)
                                    .unwrap_or(0)
                                    == 1
                                {
                                    ""
                                } else {
                                    "s"
                                },
                            )
                        };
                        layer_el = layer_el.child(
                            div()
                                .size_full()
                                .border_1()
                                .border_dashed()
                                .border_color(if is_selected {
                                    ae::white()
                                } else {
                                    Rgba {
                                        r: 0.8,
                                        g: 0.8,
                                        b: 0.8,
                                        a: 0.15,
                                    }
                                })
                                .flex()
                                .items_end()
                                .justify_start()
                                .p_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .px_1()
                                        .rounded_sm()
                                        .bg(Rgba {
                                            r: 0.1,
                                            g: 0.1,
                                            b: 0.1,
                                            a: 0.6,
                                        })
                                        .text_color(if is_selected {
                                            ae::white()
                                        } else {
                                            Rgba {
                                                r: 1.0,
                                                g: 1.0,
                                                b: 1.0,
                                                a: 0.4,
                                            }
                                        })
                                        .child(adj_label),
                                ),
                        );
                    }

                    // Selection border is rendered tightly around content geometry via overlay_curves in gizmo_els

                    // Transform gizmo for the selected layer (After Effects
                    // style): corner/edge scale handles, a rotate handle
                    // above the top edge (rotates about the pivot), and an
                    // amber pivot diamond (drag to move the anchor point
                    // without moving pixels). All math runs in composition
                    // px through the evaluated world matrix, so rotation,
                    // parenting, and off-center anchors stay exact.
                    if is_selected && layer.is_visible {
                        let giz_panel = cx.entity().clone();
                        let giz_state = self.state.clone();
                        let giz_lid = layer.id.clone();
                        let giz_fit = scale_x;
                        let giz_cw = comp_w;
                        let giz_ch = comp_h;
                        let giz_frame = frame_org;
                        let link_uniform = state
                            .active_composition()
                            .and_then(|c| c.get_layer(&layer.id))
                            .map(|l| l.transform.scale_uniform)
                            .unwrap_or(true);
                        let w2c = |p: Vec2| {
                            let w = layer.local_to_world_point(p);
                            (
                                (w.x + giz_cw / 2.0) * giz_fit,
                                (w.y + giz_ch / 2.0) * giz_fit,
                            )
                        };
                        // Window px -> composition px for drag starts.
                        let mid =
                            |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                        // Gizmo corners from the shared origin-aware local
                        // box (same helper as shell + rasterizer).
                        let [g00, g10, g11, g01] =
                            crate::raster::gizmo_local_corners(layer, base_w, base_h);
                        let c00 = w2c(g00);
                        let c10 = w2c(g10);
                        let c11 = w2c(g11);
                        let c01 = w2c(g01);
                        let anchor_l = layer.transform.anchor_point;
                        let anchor_c = w2c(anchor_l);
                        let accent = ae::white();
                        let white = Rgba {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 1.0,
                        };

                        // Window px -> composition px for drag starts (fresh
                        // copies per handle: every mouse handler owns its own).
                        // Snapshot the evaluated layer for drag-start math.
                        // Rc-shared: every handle captures it without moves.
                        let snap_layer: GizmoLayerSnap = Rc::new({
                            let giz_state = giz_state.clone();
                            let giz_lid = giz_lid.clone();
                            move |cx: &mut App| {
                                giz_state
                                    .read(cx)
                                    .evaluate_current_frame()
                                    .ok()
                                    .and_then(|stack| stack.get_layer(&giz_lid).cloned())
                            }
                        });

                        // An effect gizmo (warp / corner-pin / puppet) takes over
                        // the selected layer: hide the transform handles so
                        // overlapping dots never fight. Mask editing keeps
                        // its own handles (effects-only scope).
                        let fx_gizmo_active = layer.effects.iter().any(|e| {
                            matches!(
                                &e.effect_type,
                                compositor::EvaluatedEffectType::Warp { .. }
                                    | compositor::EvaluatedEffectType::Puppet { .. }
                                    | compositor::EvaluatedEffectType::Stock {
                                        plugin: project::StockPlugin::CornerPin,
                                        ..
                                    }
                            )
                        });
                        if !fx_gizmo_active {
                            // --- Scale handles: 4 corners (both axes) + 4 edges.
                            let corners = [("nw", c00), ("ne", c10), ("se", c11), ("sw", c01)];
                            for (tag, pos) in corners {
                                let p_h = giz_panel.clone();
                                let s_h = giz_state.clone();
                                let lid_h = giz_lid.clone();
                                let snap_h = snap_layer.clone();
                                let uni = link_uniform;
                                let (h_frame, h_fit, h_cw, h_ch) =
                                    (giz_frame, giz_fit, giz_cw, giz_ch);
                                gizmo_els.push(
                                    gizmo_dot(
                                        format!("gizmo_scale_{tag}_{}", giz_lid),
                                        pos.0,
                                        pos.1,
                                        12.0,
                                        white,
                                        accent,
                                        false,
                                    )
                                    .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                                        let (mx, my) = (
                                            event.position.x / px(1.0),
                                            event.position.y / px(1.0),
                                        );
                                        s_h.update(cx, |s, cx| {
                                            // Gizmo gesture start: checkpoint before select+drag.
                                            s.checkpoint();
                                            s.select_layer(Some(lid_h.clone()));
                                            s.preview_fast = true;
                                            cx.notify();
                                        });
                                        let (cmx, cmy) =
                                            gizmo_to_comp(mx, my, h_frame, h_fit, h_cw, h_ch);
                                        if let Some(lay) = snap_h(cx) {
                                            if let Some(loc) =
                                                lay.world_to_local_point(Vec2::new(cmx, cmy))
                                            {
                                                let a = lay.transform.anchor_point;
                                                let sc = lay.transform.scale;
                                                let winv = lay.transform.world_matrix.inverse();
                                                p_h.update(cx, |this, cx| {
                                                    this.gizmo_drag =
                                                        Some(ViewerGizmoDrag::Scale {
                                                            layer_id: lid_h.clone(),
                                                            uniform: uni,
                                                            use_x: true,
                                                            use_y: true,
                                                            start_scale: sc,
                                                            start_local: loc,
                                                            anchor_local: a,
                                                            start_world_inv: winv,
                                                        });
                                                    cx.notify();
                                                });
                                            }
                                        }
                                    })
                                    .test_support()
                                    .into_any_element(),
                                );
                            }
                            let edges = [
                                ("n", mid(c00, c10), false, true),
                                ("s", mid(c11, c01), false, true),
                                ("w", mid(c00, c01), true, false),
                                ("e", mid(c10, c11), true, false),
                            ];
                            for (tag, pos, ux, uy) in edges {
                                let p_h = giz_panel.clone();
                                let s_h = giz_state.clone();
                                let lid_h = giz_lid.clone();
                                let snap_h = snap_layer.clone();
                                let uni = link_uniform;
                                let (h_frame, h_fit, h_cw, h_ch) =
                                    (giz_frame, giz_fit, giz_cw, giz_ch);
                                gizmo_els.push(
                                    gizmo_dot(
                                        format!("gizmo_scale_{tag}_{}", giz_lid),
                                        pos.0,
                                        pos.1,
                                        10.0,
                                        white,
                                        accent,
                                        true,
                                    )
                                    .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                                        let (mx, my) = (
                                            event.position.x / px(1.0),
                                            event.position.y / px(1.0),
                                        );
                                        s_h.update(cx, |s, cx| {
                                            // Gizmo gesture start: checkpoint before select+drag.
                                            s.checkpoint();
                                            s.select_layer(Some(lid_h.clone()));
                                            s.preview_fast = true;
                                            cx.notify();
                                        });
                                        let (cmx, cmy) =
                                            gizmo_to_comp(mx, my, h_frame, h_fit, h_cw, h_ch);
                                        if let Some(lay) = snap_h(cx) {
                                            if let Some(loc) =
                                                lay.world_to_local_point(Vec2::new(cmx, cmy))
                                            {
                                                let a = lay.transform.anchor_point;
                                                let sc = lay.transform.scale;
                                                let winv = lay.transform.world_matrix.inverse();
                                                p_h.update(cx, |this, cx| {
                                                    this.gizmo_drag =
                                                        Some(ViewerGizmoDrag::Scale {
                                                            layer_id: lid_h.clone(),
                                                            uniform: uni && !(ux ^ uy),
                                                            use_x: ux,
                                                            use_y: uy,
                                                            start_scale: sc,
                                                            start_local: loc,
                                                            anchor_local: a,
                                                            start_world_inv: winv,
                                                        });
                                                    cx.notify();
                                                });
                                            }
                                        }
                                    })
                                    .test_support()
                                    .into_any_element(),
                                );
                            }

                            // --- Rotate handle above the top edge.
                            {
                                let top_mid = mid(c00, c10);
                                let center = mid(c00, c11);
                                let mut tx = c10.0 - c00.0;
                                let mut ty = c10.1 - c00.1;
                                let len = (tx * tx + ty * ty).sqrt().max(1.0);
                                tx /= len;
                                ty /= len;
                                let mut nx = -ty;
                                let mut ny = tx;
                                if nx * (top_mid.0 - center.0) + ny * (top_mid.1 - center.1) < 0.0 {
                                    nx = -nx;
                                    ny = -ny;
                                }
                                let rp = (top_mid.0 + nx * 26.0, top_mid.1 + ny * 26.0);
                                let p_h = giz_panel.clone();
                                let s_h = giz_state.clone();
                                let lid_h = giz_lid.clone();
                                let snap_h = snap_layer.clone();
                                let (h_frame, h_fit, h_cw, h_ch) =
                                    (giz_frame, giz_fit, giz_cw, giz_ch);
                                gizmo_els.push(
                                    gizmo_dot(
                                        format!("gizmo_rotate_{}", giz_lid),
                                        rp.0,
                                        rp.1,
                                        14.0,
                                        accent,
                                        white,
                                        true,
                                    )
                                    .child(icon_box(IconName::RotateCw))
                                    .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                                        let (mx, my) = (
                                            event.position.x / px(1.0),
                                            event.position.y / px(1.0),
                                        );
                                        s_h.update(cx, |s, cx| {
                                            // Gizmo gesture start: checkpoint before select+drag.
                                            s.checkpoint();
                                            s.select_layer(Some(lid_h.clone()));
                                            s.preview_fast = true;
                                            cx.notify();
                                        });
                                        let (cmx, cmy) =
                                            gizmo_to_comp(mx, my, h_frame, h_fit, h_cw, h_ch);
                                        if let Some(lay) = snap_h(cx) {
                                            let a = lay.transform.anchor_point;
                                            let aw = lay.local_to_world_point(a);
                                            let ang = (cmy - aw.y).atan2(cmx - aw.x);
                                            let rot = lay.transform.rotation;
                                            p_h.update(cx, |this, cx| {
                                                this.gizmo_drag = Some(ViewerGizmoDrag::Rotate {
                                                    layer_id: lid_h.clone(),
                                                    start_rot: rot,
                                                    start_angle: ang,
                                                });
                                                cx.notify();
                                            });
                                        }
                                    })
                                    .test_support()
                                    .into_any_element(),
                                );
                            }

                            // --- Pivot diamond (amber): drag to move the anchor.
                            {
                                let p_h = giz_panel.clone();
                                let s_h = giz_state.clone();
                                let lid_h = giz_lid.clone();
                                let snap_h = snap_layer.clone();
                                let (h_frame, h_fit, h_cw, h_ch) =
                                    (giz_frame, giz_fit, giz_cw, giz_ch);
                                gizmo_els.push(
                                    gizmo_dot(
                                        format!("gizmo_anchor_{}", giz_lid),
                                        anchor_c.0,
                                        anchor_c.1,
                                        12.0,
                                        Rgba {
                                            r: 0.96,
                                            g: 0.62,
                                            b: 0.04,
                                            a: 1.0,
                                        },
                                        white,
                                        true,
                                    )
                                    .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                                        let (mx, my) = (
                                            event.position.x / px(1.0),
                                            event.position.y / px(1.0),
                                        );
                                        s_h.update(cx, |s, cx| {
                                            // Gizmo gesture start: checkpoint before select+drag.
                                            s.checkpoint();
                                            s.select_layer(Some(lid_h.clone()));
                                            s.preview_fast = true;
                                            cx.notify();
                                        });
                                        let (cmx, cmy) =
                                            gizmo_to_comp(mx, my, h_frame, h_fit, h_cw, h_ch);
                                        if let Some(lay) = snap_h(cx) {
                                            if let Some(loc) =
                                                lay.world_to_local_point(Vec2::new(cmx, cmy))
                                            {
                                                p_h.update(cx, |this, cx| {
                                                    this.gizmo_drag =
                                                        Some(ViewerGizmoDrag::Anchor {
                                                            layer_id: lid_h.clone(),
                                                            start_local: loc,
                                                        });
                                                    cx.notify();
                                                });
                                            }
                                        }
                                    })
                                    .test_support()
                                    .into_any_element(),
                                );
                            }
                        }

                        // --- Mask Path Editor overlay: continuous vector curves for
                        // every mask, draggable nodes + tangent handles with leader lines for
                        // the active edit target. Shared Path model drives
                        // masks, pen shapes, motion and text paths alike.
                        {
                            let mut overlay_curves: Vec<OverlayCurve> = Vec::new();
                            let mut overlay_leaders: Vec<OverlayLeader> = Vec::new();
                            let mut overlay_dots: Vec<AnyElement> = Vec::new();

                            // Tight accent selection outline around content geometry
                            overlay_curves.push(OverlayCurve {
                                points: vec![
                                    gpui::point(gpui::px(c00.0), gpui::px(c00.1)),
                                    gpui::point(gpui::px(c10.0), gpui::px(c10.1)),
                                    gpui::point(gpui::px(c11.0), gpui::px(c11.1)),
                                    gpui::point(gpui::px(c01.0), gpui::px(c01.1)),
                                    gpui::point(gpui::px(c00.0), gpui::px(c00.1)),
                                ],
                                color: accent,
                                thickness: 1.5,
                            });

                            let edit_target: Option<(String, String)> =
                                giz_state.read(cx).active_mask_edit.clone();
                            for mask in &layer.masks {
                                let mid = mask.id.clone();
                                let is_active = edit_target == Some((giz_lid.clone(), mid.clone()));
                                let full = layer.world_matrix() * mask.transform.local_matrix;
                                let m2c = |p: Vec2| {
                                    let w = full.transform_point(p);
                                    (
                                        (w.x + giz_cw / 2.0) * giz_fit,
                                        (w.y + giz_ch / 2.0) * giz_fit,
                                    )
                                };
                                let dim = if mask.enabled { 1.0 } else { 0.3 };
                                let curve_col = if is_active {
                                    Rgba {
                                        r: 1.0,
                                        g: 0.85,
                                        b: 0.25,
                                        a: 0.95 * dim,
                                    }
                                } else {
                                    Rgba {
                                        r: 1.0,
                                        g: 0.85,
                                        b: 0.25,
                                        a: 0.45 * dim,
                                    }
                                };
                                // Continuous vector curve outline
                                let flat = mask.path.flatten(0.5);
                                if flat.len() >= 2 {
                                    let mut pts = Vec::with_capacity(flat.len() + 1);
                                    for p in &flat {
                                        let (cxp, cyp) = m2c(*p);
                                        pts.push(gpui::point(gpui::px(cxp), gpui::px(cyp)));
                                    }
                                    if mask.path.closed && pts.len() >= 3 {
                                        pts.push(pts[0]);
                                    }
                                    overlay_curves.push(OverlayCurve {
                                        points: pts,
                                        color: curve_col,
                                        thickness: if is_active { 2.0 } else { 1.5 },
                                    });
                                }
                                // Nodes (+ handles for the selected node).
                                for (idx, node) in mask.path.points.iter().enumerate() {
                                    let (nx, ny) = m2c(node.pos);
                                    let node_w = full.transform_point(node.pos);
                                    // NOTE: read panel state from `self`
                                    // directly — `cx.read()` on our own
                                    // entity panics inside render.
                                    let is_sel = is_active && self.mask_edit_point == Some(idx);
                                    let p_h = giz_panel.clone();
                                    let s_h = giz_state.clone();
                                    let lid_h = giz_lid.clone();
                                    let mid_h = mid.clone();
                                    let s_r = giz_state.clone();
                                    let lid_r = giz_lid.clone();
                                    let mid_r = mid.clone();
                                    let (h_frame, h_fit, h_cw, h_ch) =
                                        (giz_frame, giz_fit, giz_cw, giz_ch);
                                    let dot_col = if is_sel {
                                        Rgba {
                                            r: 0.96,
                                            g: 0.62,
                                            b: 0.04,
                                            a: 1.0,
                                        }
                                    } else {
                                        Rgba {
                                            r: 1.0,
                                            g: 1.0,
                                            b: 1.0,
                                            a: 0.9 * dim + 0.1,
                                        }
                                    };
                                    overlay_dots.push(
                                        gizmo_dot(
                                            format!("mask_node_{}_{}", mid, idx),
                                            nx,
                                            ny,
                                            if is_sel { 11.0 } else { 9.0 },
                                            dot_col,
                                            accent,
                                            true,
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            move |event, _window, cx| {
                                                let (mx, my) = (
                                                    event.position.x / px(1.0),
                                                    event.position.y / px(1.0),
                                                );
                                                let mut closed = false;
                                                s_h.update(cx, |s, cx| {
                                                    s.checkpoint();
                                                    s.select_layer(Some(lid_h.clone()));
                                                    if s.active_tool == EditorTool::Pen && idx == 0
                                                    {
                                                        if let Some(comp) =
                                                            s.active_composition_mut()
                                                        {
                                                            if let Some(layer) =
                                                                comp.get_layer_mut(&lid_h)
                                                            {
                                                                if let Some(mask) =
                                                                    layer.get_mask_mut(&mid_h)
                                                                {
                                                                    if mask.path.value.points.len()
                                                                        >= 3
                                                                        && !mask.path.value.closed
                                                                    {
                                                                        mask.path.value.close();
                                                                        s.set_active_mask_edit(
                                                                            None,
                                                                        );
                                                                        closed = true;
                                                                        cx.notify();
                                                                        return;
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                    s.set_active_mask_edit(Some((
                                                        lid_h.clone(),
                                                        mid_h.clone(),
                                                    )));
                                                    s.preview_fast = true;
                                                    cx.notify();
                                                });
                                                if closed {
                                                    return;
                                                }
                                                let (cur_cmx, cur_cmy) = gizmo_to_comp(
                                                    mx, my, h_frame, h_fit, h_cw, h_ch,
                                                );
                                                // Exact comp-space grab offset keeps the
                                                // point under the cursor without phantom window offsets.
                                                let grab = (cur_cmx - node_w.x, cur_cmy - node_w.y);
                                                p_h.update(cx, |this, cx| {
                                                    this.mask_edit_point = Some(idx);
                                                    this.mask_down_moved = false;
                                                    this.mask_drag = Some(MaskDrag {
                                                        layer_id: lid_h.clone(),
                                                        mask_id: mid_h.clone(),
                                                        index: idx,
                                                        kind: MaskDragKind::Point,
                                                        grab_offset: grab,
                                                    });
                                                    cx.notify();
                                                });
                                            },
                                        )
                                        .on_mouse_down(MouseButton::Right, {
                                            move |_event, _window, cx| {
                                                s_r.update(cx, |s, cx| {
                                                    let _ =
                                                        s.delete_mask_point(&lid_r, &mid_r, idx);
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .into_any_element(),
                                    );
                                    // Tangent handles for the selected node.
                                    if is_sel {
                                        for (is_in, tip) in
                                            [(true, node.in_abs()), (false, node.out_abs())]
                                        {
                                            let (hx, hy) = m2c(tip);
                                            let tip_w = full.transform_point(tip);
                                            if (hx - nx).abs() > 0.5 || (hy - ny).abs() > 0.5 {
                                                overlay_leaders.push(OverlayLeader {
                                                    p0: gpui::point(gpui::px(nx), gpui::px(ny)),
                                                    p1: gpui::point(gpui::px(hx), gpui::px(hy)),
                                                    color: Rgba {
                                                        r: 0.35,
                                                        g: 0.85,
                                                        b: 1.0,
                                                        a: 0.8,
                                                    },
                                                    thickness: 1.5,
                                                });
                                            }
                                            let p_hh = giz_panel.clone();
                                            let s_hh = giz_state.clone();
                                            let lid_hh = giz_lid.clone();
                                            let mid_hh = mid.clone();
                                            let (hh_frame, hh_fit, hh_cw, hh_ch) =
                                                (giz_frame, giz_fit, giz_cw, giz_ch);
                                            let _ = (hh_frame, hh_fit, hh_cw, hh_ch);
                                            overlay_dots.push(
                                                gizmo_dot(
                                                    format!(
                                                        "mask_handle_{}_{}_{}",
                                                        mid,
                                                        idx,
                                                        if is_in { "in" } else { "out" }
                                                    ),
                                                    hx,
                                                    hy,
                                                    11.0,
                                                    Rgba {
                                                        r: 0.35,
                                                        g: 0.85,
                                                        b: 1.0,
                                                        a: 1.0,
                                                    },
                                                    white,
                                                    true,
                                                )
                                                .hover(|s| {
                                                    s.bg(Rgba {
                                                        r: 0.6,
                                                        g: 0.95,
                                                        b: 1.0,
                                                        a: 1.0,
                                                    })
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |event, _window, cx| {
                                                        let (mx, my) = (
                                                            event.position.x / px(1.0),
                                                            event.position.y / px(1.0),
                                                        );
                                                        s_hh.update(cx, |s, cx| {
                                                            s.checkpoint();
                                                            s.select_layer(Some(lid_hh.clone()));
                                                            s.set_active_mask_edit(Some((
                                                                lid_hh.clone(),
                                                                mid_hh.clone(),
                                                            )));
                                                            s.preview_fast = true;
                                                            cx.notify();
                                                        });
                                                        let (cur_cmx, cur_cmy) = gizmo_to_comp(
                                                            mx, my, hh_frame, hh_fit, hh_cw, hh_ch,
                                                        );
                                                        let grab =
                                                            (cur_cmx - tip_w.x, cur_cmy - tip_w.y);
                                                        p_hh.update(cx, |this, cx| {
                                                            this.mask_edit_point = Some(idx);
                                                            this.mask_down_moved = true;
                                                            this.mask_drag = Some(MaskDrag {
                                                                layer_id: lid_hh.clone(),
                                                                mask_id: mid_hh.clone(),
                                                                index: idx,
                                                                kind: if is_in {
                                                                    MaskDragKind::InHandle
                                                                } else {
                                                                    MaskDragKind::OutHandle
                                                                },
                                                                grab_offset: grab,
                                                            });
                                                            cx.notify();
                                                        });
                                                    },
                                                )
                                                .into_any_element(),
                                            );
                                        }
                                    }
                                }
                            }

                            // --- Warp lattice overlay: draggable pin grid for
                            // the selected layer's first warp effect (AE Mesh
                            // Warp style). Pins live in the evaluated effect;
                            // drags commit to the model via move_warp_pin_live.
                            if is_selected {
                                if let Some(fx) = layer.effects.iter().find(|e| {
                                    matches!(
                                        &e.effect_type,
                                        compositor::EvaluatedEffectType::Warp { .. }
                                    )
                                }) {
                                    if let compositor::EvaluatedEffectType::Warp {
                                        pins,
                                        cols,
                                        rows,
                                        ..
                                    } = &fx.effect_type
                                    {
                                        let (wcols, wrows) = project::warp::grid_dims(*cols, *rows);
                                        let warp_origin = local_box.min;
                                        let warp_size = Vec2::new(base_w, base_h);
                                        let wfull = layer.world_matrix();
                                        let w2c = |p: Vec2| {
                                            let w = wfull.transform_point(p);
                                            (
                                                (w.x + giz_cw / 2.0) * giz_fit,
                                                (w.y + giz_ch / 2.0) * giz_fit,
                                            )
                                        };
                                        let warp_col = Rgba {
                                            r: 0.65,
                                            g: 0.45,
                                            b: 1.0,
                                            a: 0.9,
                                        };
                                        let pin_tip = |idx: usize| -> Vec2 {
                                            let col = idx % wcols.max(1);
                                            let row = idx / wcols.max(1);
                                            let base = project::warp::pin_base(
                                                col,
                                                row,
                                                wcols,
                                                wrows,
                                                warp_origin,
                                                warp_size,
                                            );
                                            let (dx, dy) = pins
                                                .get(idx)
                                                .map(|p| (p.dx, p.dy))
                                                .unwrap_or((0.0, 0.0));
                                            Vec2::new(base.x + dx, base.y + dy)
                                        };
                                        // Lattice rows + columns as curves.
                                        for r in 0..wrows {
                                            let mut pts = Vec::with_capacity(wcols);
                                            for c in 0..wcols {
                                                let (cxp, cyp) = w2c(pin_tip(r * wcols + c));
                                                pts.push(gpui::point(gpui::px(cxp), gpui::px(cyp)));
                                            }
                                            overlay_curves.push(OverlayCurve {
                                                points: pts,
                                                color: warp_col,
                                                thickness: 1.5,
                                            });
                                        }
                                        for c in 0..wcols {
                                            let mut pts = Vec::with_capacity(wrows);
                                            for r in 0..wrows {
                                                let (cxp, cyp) = w2c(pin_tip(r * wcols + c));
                                                pts.push(gpui::point(gpui::px(cxp), gpui::px(cyp)));
                                            }
                                            overlay_curves.push(OverlayCurve {
                                                points: pts,
                                                color: warp_col,
                                                thickness: 1.5,
                                            });
                                        }
                                        // Draggable pins (right-click resets one).
                                        for idx in 0..wcols * wrows {
                                            let tip = pin_tip(idx);
                                            let tip_w = wfull.transform_point(tip);
                                            let (pdx, pdy) = pins
                                                .get(idx)
                                                .map(|p| (p.dx, p.dy))
                                                .unwrap_or((0.0, 0.0));
                                            let pbase = Vec2::new(tip.x - pdx, tip.y - pdy);
                                            let (nx, ny) = w2c(tip);
                                            let p_wh = giz_panel.clone();
                                            let s_wh = giz_state.clone();
                                            let lid_wh = giz_lid.clone();
                                            let eid_wh = fx.id.clone();
                                            let s_wr = giz_state.clone();
                                            let lid_wr = giz_lid.clone();
                                            let eid_wr = fx.id.clone();
                                            let (h_frame, h_fit, h_cw, h_ch) =
                                                (giz_frame, giz_fit, giz_cw, giz_ch);
                                            overlay_dots.push(
                                                gizmo_dot(
                                                    format!(
                                                        "warp_pin_{}_{}_{}",
                                                        giz_lid, eid_wh, idx
                                                    ),
                                                    nx,
                                                    ny,
                                                    9.0,
                                                    Rgba {
                                                        r: 0.65,
                                                        g: 0.45,
                                                        b: 1.0,
                                                        a: 1.0,
                                                    },
                                                    white,
                                                    true,
                                                )
                                                .test_support()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |event, _window, cx| {
                                                        let (mx, my) = (
                                                            event.position.x / px(1.0),
                                                            event.position.y / px(1.0),
                                                        );
                                                        s_wh.update(cx, |s, cx| {
                                                            s.checkpoint();
                                                            s.select_layer(Some(lid_wh.clone()));
                                                            s.preview_fast = true;
                                                            cx.notify();
                                                        });
                                                        let (cur_cmx, cur_cmy) = gizmo_to_comp(
                                                            mx, my, h_frame, h_fit, h_cw, h_ch,
                                                        );
                                                        let grab =
                                                            (cur_cmx - tip_w.x, cur_cmy - tip_w.y);
                                                        p_wh.update(cx, |this, cx| {
                                                            this.mask_down_moved = false;
                                                            this.warp_drag = Some(WarpDrag {
                                                                layer_id: lid_wh.clone(),
                                                                effect_id: eid_wh.clone(),
                                                                pin_index: idx,
                                                                base: pbase,
                                                                grab_offset: grab,
                                                            });
                                                            cx.notify();
                                                        });
                                                    },
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Right,
                                                    move |_event, _window, cx| {
                                                        s_wr.update(cx, |s, cx| {
                                                            s.checkpoint();
                                                            let _ = s.move_warp_pin_live(
                                                                &lid_wr, &eid_wr, idx, 0.0, 0.0,
                                                            );
                                                            cx.notify();
                                                        });
                                                    },
                                                )
                                                .into_any_element(),
                                            );
                                        }
                                    }
                                }
                            }

                            // --- Corner-pin overlay: draggable quad for the
                            // selected layer's first CornerPin stock effect.
                            // Params are unit-space (descriptor order); the
                            // kernel backward-maps, so the box never clips.
                            if is_selected {
                                if let Some(fx) = layer.effects.iter().find(|e| {
                                    matches!(
                                        &e.effect_type,
                                        compositor::EvaluatedEffectType::Stock {
                                            plugin: project::StockPlugin::CornerPin,
                                            ..
                                        }
                                    )
                                }) {
                                    if let compositor::EvaluatedEffectType::Stock {
                                        plugin,
                                        params,
                                        ..
                                    } = &fx.effect_type
                                    {
                                        use compositor::fx::stock_p;
                                        let corner_uv = |i: usize| -> (f32, f32) {
                                            (
                                                stock_p(*plugin, params, i * 2),
                                                stock_p(*plugin, params, i * 2 + 1),
                                            )
                                        };
                                        let cfull = layer.world_matrix();
                                        let c2c = |p: Vec2| {
                                            let w = cfull.transform_point(p);
                                            (
                                                (w.x + giz_cw / 2.0) * giz_fit,
                                                (w.y + giz_ch / 2.0) * giz_fit,
                                            )
                                        };
                                        let corner_col = Rgba {
                                            r: 1.0,
                                            g: 0.55,
                                            b: 0.15,
                                            a: 0.95,
                                        };
                                        // Closed quad through the corners.
                                        let mut quad = Vec::with_capacity(5);
                                        for i in 0..4 {
                                            let (ux, uy) = corner_uv(i);
                                            let tip = Vec2::new(
                                                local_box.min.x + ux * base_w,
                                                local_box.min.y + uy * base_h,
                                            );
                                            let (cxp, cyp) = c2c(tip);
                                            quad.push(gpui::point(gpui::px(cxp), gpui::px(cyp)));
                                        }
                                        quad.push(quad[0]);
                                        overlay_curves.push(OverlayCurve {
                                            points: quad,
                                            color: corner_col,
                                            thickness: 2.0,
                                        });
                                        for (i, (reset_x, reset_y, reset_dx, reset_dy)) in
                                            CORNER_PIN_PARAMS.iter().copied().enumerate()
                                        {
                                            let (ux, uy) = corner_uv(i);
                                            let tip = Vec2::new(
                                                local_box.min.x + ux * base_w,
                                                local_box.min.y + uy * base_h,
                                            );
                                            let tip_w = cfull.transform_point(tip);
                                            let (nx, ny) = c2c(tip);
                                            let p_ch = giz_panel.clone();
                                            let s_ch = giz_state.clone();
                                            let lid_ch = giz_lid.clone();
                                            let eid_ch = fx.id.clone();
                                            let s_cr = giz_state.clone();
                                            let lid_cr = giz_lid.clone();
                                            let eid_cr = fx.id.clone();
                                            let (h_frame, h_fit, h_cw, h_ch) =
                                                (giz_frame, giz_fit, giz_cw, giz_ch);
                                            let origin = local_box.min;
                                            let size = Vec2::new(base_w, base_h);
                                            overlay_dots.push(
                                                gizmo_dot(
                                                    format!(
                                                        "corner_pin_{}_{}_{}",
                                                        giz_lid, eid_ch, i
                                                    ),
                                                    nx,
                                                    ny,
                                                    11.0,
                                                    corner_col,
                                                    white,
                                                    false,
                                                )
                                                .test_support()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |event, _window, cx| {
                                                        let (mx, my) = (
                                                            event.position.x / px(1.0),
                                                            event.position.y / px(1.0),
                                                        );
                                                        s_ch.update(cx, |s, cx| {
                                                            s.checkpoint();
                                                            s.select_layer(Some(lid_ch.clone()));
                                                            s.preview_fast = true;
                                                            cx.notify();
                                                        });
                                                        let (cur_cmx, cur_cmy) = gizmo_to_comp(
                                                            mx, my, h_frame, h_fit, h_cw, h_ch,
                                                        );
                                                        let grab =
                                                            (cur_cmx - tip_w.x, cur_cmy - tip_w.y);
                                                        p_ch.update(cx, |this, cx| {
                                                            this.mask_down_moved = false;
                                                            this.corner_drag = Some(CornerDrag {
                                                                layer_id: lid_ch.clone(),
                                                                effect_id: eid_ch.clone(),
                                                                corner: i,
                                                                origin,
                                                                size,
                                                                grab_offset: grab,
                                                            });
                                                            cx.notify();
                                                        });
                                                    },
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Right,
                                                    move |_event, _window, cx| {
                                                        s_cr.update(cx, |s, cx| {
                                                            s.checkpoint();
                                                            let _ = s.move_stock_param_live(
                                                                &lid_cr, &eid_cr, reset_x, reset_dx,
                                                            );
                                                            let _ = s.move_stock_param_live(
                                                                &lid_cr, &eid_cr, reset_y, reset_dy,
                                                            );
                                                            cx.notify();
                                                        });
                                                    },
                                                )
                                                .into_any_element(),
                                            );
                                        }
                                    }
                                }
                            }

                            // --- Puppet-pin overlay: free pins for the selected
                            // layer's first Puppet effect. Rest positions are
                            // content-space (layer-local minus the box origin);
                            // the kernel backward-maps, so dragged areas never
                            // clip. Double-click the layer adds a pin,
                            // right-click a pin deletes it.
                            if is_selected {
                                if let Some(fx) = layer.effects.iter().find(|e| {
                                    matches!(
                                        &e.effect_type,
                                        compositor::EvaluatedEffectType::Puppet { .. }
                                    )
                                }) {
                                    if let compositor::EvaluatedEffectType::Puppet {
                                        pins, ..
                                    } = &fx.effect_type
                                    {
                                        let pfull = layer.world_matrix();
                                        let p2c = |p: Vec2| {
                                            let w = pfull.transform_point(p);
                                            (
                                                (w.x + giz_cw / 2.0) * giz_fit,
                                                (w.y + giz_ch / 2.0) * giz_fit,
                                            )
                                        };
                                        let puppet_col = Rgba {
                                            r: 0.3,
                                            g: 0.9,
                                            b: 0.5,
                                            a: 0.95,
                                        };
                                        let origin = local_box.min;
                                        let tip_of = |p: &project::PuppetDeform| -> Vec2 {
                                            Vec2::new(origin.x + p.x + p.dx, origin.y + p.y + p.dy)
                                        };
                                        let rest_of = |p: &project::PuppetDeform| -> Vec2 {
                                            Vec2::new(origin.x + p.x, origin.y + p.y)
                                        };
                                        // Rest-to-tip spokes show the deformation.
                                        for p in pins.iter() {
                                            let (rx, ry) = p2c(rest_of(p));
                                            let (tx, ty) = p2c(tip_of(p));
                                            overlay_curves.push(OverlayCurve {
                                                points: vec![
                                                    gpui::point(gpui::px(rx), gpui::px(ry)),
                                                    gpui::point(gpui::px(tx), gpui::px(ty)),
                                                ],
                                                color: puppet_col,
                                                thickness: 1.5,
                                            });
                                        }
                                        // No pins yet: a ghost dot at the content center;
                                        // clicking it materializes the first pin there
                                        // (same as double-clicking the layer).
                                        if pins.is_empty() {
                                            let center = Vec2::new(
                                                origin.x + base_w / 2.0,
                                                origin.y + base_h / 2.0,
                                            );
                                            let (nx, ny) = p2c(center);
                                            let s_add = giz_state.clone();
                                            let lid_add = giz_lid.clone();
                                            let eid_add = fx.id.clone();
                                            let (ccx, ccy) = (base_w / 2.0, base_h / 2.0);
                                            overlay_dots.push(
                                                gizmo_dot(
                                                    format!("puppet_add_{}_{}", giz_lid, eid_add),
                                                    nx,
                                                    ny,
                                                    12.0,
                                                    white,
                                                    puppet_col,
                                                    true,
                                                )
                                                .test_support()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |_event, _window, cx| {
                                                        s_add.update(cx, |s, cx| {
                                                            s.checkpoint();
                                                            s.select_layer(Some(lid_add.clone()));
                                                            cx.notify();
                                                        });
                                                        let lid = lid_add.clone();
                                                        let eid = eid_add.clone();
                                                        s_add.update(cx, |s, cx| {
                                                            let _ = s.add_puppet_pin(
                                                                &lid, &eid, ccx, ccy,
                                                            );
                                                            cx.notify();
                                                        });
                                                    },
                                                )
                                                .into_any_element(),
                                            );
                                        }
                                        for (idx, p) in pins.iter().enumerate() {
                                            let tip = tip_of(p);
                                            let tip_w = pfull.transform_point(tip);
                                            let (nx, ny) = p2c(tip);
                                            let p_ph = giz_panel.clone();
                                            let s_ph = giz_state.clone();
                                            let lid_ph = giz_lid.clone();
                                            let eid_ph = fx.id.clone();
                                            let s_pr = giz_state.clone();
                                            let lid_pr = giz_lid.clone();
                                            let eid_pr = fx.id.clone();
                                            let (h_frame, h_fit, h_cw, h_ch) =
                                                (giz_frame, giz_fit, giz_cw, giz_ch);
                                            let rest = Vec2::new(p.x, p.y);
                                            overlay_dots.push(
                                                gizmo_dot(
                                                    format!(
                                                        "puppet_pin_{}_{}_{}",
                                                        giz_lid, eid_ph, idx
                                                    ),
                                                    nx,
                                                    ny,
                                                    10.0,
                                                    puppet_col,
                                                    white,
                                                    true,
                                                )
                                                .test_support()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |event, _window, cx| {
                                                        let (mx, my) = (
                                                            event.position.x / px(1.0),
                                                            event.position.y / px(1.0),
                                                        );
                                                        s_ph.update(cx, |s, cx| {
                                                            s.checkpoint();
                                                            s.select_layer(Some(lid_ph.clone()));
                                                            s.preview_fast = true;
                                                            cx.notify();
                                                        });
                                                        let (cur_cmx, cur_cmy) = gizmo_to_comp(
                                                            mx, my, h_frame, h_fit, h_cw, h_ch,
                                                        );
                                                        let grab =
                                                            (cur_cmx - tip_w.x, cur_cmy - tip_w.y);
                                                        p_ph.update(cx, |this, cx| {
                                                            this.mask_down_moved = false;
                                                            this.puppet_drag = Some(PuppetDrag {
                                                                layer_id: lid_ph.clone(),
                                                                effect_id: eid_ph.clone(),
                                                                pin_index: idx,
                                                                rest,
                                                                origin,
                                                                grab_offset: grab,
                                                            });
                                                            cx.notify();
                                                        });
                                                    },
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Right,
                                                    move |_event, _window, cx| {
                                                        s_pr.update(cx, |s, cx| {
                                                            let _ = s.remove_puppet_pin(
                                                                &lid_pr, &eid_pr, idx,
                                                            );
                                                            cx.notify();
                                                        });
                                                    },
                                                )
                                                .into_any_element(),
                                            );
                                        }
                                    }
                                }
                            }

                            // --- Pen/shape path overlay: continuous spline curves
                            // (+ nodes) for the selected layer's own paths, so
                            // pen work is always visible, not just masks.
                            {
                                let mut pen_paths: Vec<project::Path> = Vec::new();
                                match &layer.source {
                                    LayerSource::Shape {
                                        shape_type: ShapeType::Path { path_data, .. },
                                    } => {
                                        pen_paths.push(project::Path::from_svg(path_data));
                                    }
                                    LayerSource::Text {
                                        text_path: Some(tp),
                                        ..
                                    } => {
                                        pen_paths.push(tp.clone());
                                    }
                                    _ => {}
                                }
                                let pen_col = Rgba {
                                    r: 0.4,
                                    g: 0.8,
                                    b: 1.0,
                                    a: 0.95,
                                };
                                for path in &pen_paths {
                                    let flat = path.flatten(0.5);
                                    if flat.len() >= 2 {
                                        let mut pts = Vec::with_capacity(flat.len() + 1);
                                        for p in &flat {
                                            let w = layer.local_to_world_point(*p);
                                            let cxp = (w.x + giz_cw / 2.0) * giz_fit;
                                            let cyp = (w.y + giz_ch / 2.0) * giz_fit;
                                            pts.push(gpui::point(gpui::px(cxp), gpui::px(cyp)));
                                        }
                                        if path.closed && pts.len() >= 3 {
                                            pts.push(pts[0]);
                                        }
                                        overlay_curves.push(OverlayCurve {
                                            points: pts,
                                            color: pen_col,
                                            thickness: 2.0,
                                        });
                                    }
                                    for node in path.points.iter() {
                                        let w = layer.local_to_world_point(node.pos);
                                        let cxp = (w.x + giz_cw / 2.0) * giz_fit;
                                        let cyp = (w.y + giz_ch / 2.0) * giz_fit;
                                        overlay_dots.push(
                                            gizmo_dot(
                                                format!(
                                                    "pen_node_{}_{}_{}",
                                                    giz_lid,
                                                    cxp.round() as i32,
                                                    cyp.round() as i32
                                                ),
                                                cxp,
                                                cyp,
                                                8.0,
                                                Rgba {
                                                    r: 0.4,
                                                    g: 0.8,
                                                    b: 1.0,
                                                    a: 1.0,
                                                },
                                                white,
                                                true,
                                            )
                                            .into_any_element(),
                                        );
                                    }
                                }
                            }

                            // Render smooth continuous vector curves and handle leader lines in canvas
                            if !overlay_curves.is_empty() || !overlay_leaders.is_empty() {
                                let curves = overlay_curves;
                                let leaders = overlay_leaders;
                                gizmo_els.push(
                                    div()
                                        .id("pen_curve_overlay")
                                        .test_support()
                                        .absolute()
                                        .size_full()
                                        .child(
                                            gpui::canvas(
                                                move |_bounds, _window, _cx| {},
                                                move |bounds, _, window, _cx| {
                                                    let ox = bounds.origin.x;
                                                    let oy = bounds.origin.y;
                                                    for curve in &curves {
                                                        if curve.points.len() >= 2 {
                                                            let shifted: Vec<
                                                                gpui::Point<gpui::Pixels>,
                                                            > = curve
                                                                .points
                                                                .iter()
                                                                .map(|p| {
                                                                    gpui::point(p.x + ox, p.y + oy)
                                                                })
                                                                .collect();
                                                            let mut path =
                                                                gpui::Path::new(shifted[0]);
                                                            for seg in shifted.windows(2) {
                                                                draw_line_segment(
                                                                    &mut path,
                                                                    seg[0],
                                                                    seg[1],
                                                                    curve.thickness,
                                                                );
                                                            }
                                                            window.paint_path(path, curve.color);
                                                        }
                                                    }
                                                    for leader in &leaders {
                                                        let p0 = gpui::point(
                                                            leader.p0.x + ox,
                                                            leader.p0.y + oy,
                                                        );
                                                        let p1 = gpui::point(
                                                            leader.p1.x + ox,
                                                            leader.p1.y + oy,
                                                        );
                                                        let mut path = gpui::Path::new(p0);
                                                        draw_line_segment(
                                                            &mut path,
                                                            p0,
                                                            p1,
                                                            leader.thickness,
                                                        );
                                                        window.paint_path(path, leader.color);
                                                    }
                                                },
                                            )
                                            .absolute()
                                            .size_full(),
                                        )
                                        .into_any_element(),
                                );
                            }
                            gizmo_els.extend(overlay_dots);
                        }
                    }

                    elements.push(layer_el.into_any_element());
                }
                // render_layers() walks bottom-to-top; picking needs
                // topmost-first.
                self.pick_boxes = pick_list.into_iter().rev().collect();
                self.canvas_comp_buf = canvas_comp;
                (elements, gizmo_els)
            }
            None => {
                self.pick_boxes = Vec::new();
                (Vec::new(), Vec::new())
            }
        };
        // (Viewer tool strip removed: the top toolbar is the single tool
        // home; its quick-add [+] button moved there too.)

        div()
            .id("composition_panel")
            .test_support()
            .track_focus(&self.focus_handle)
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                if !event.dragging() {
                    if this.is_dragging_canvas {
                        this.is_dragging_canvas = false;
                        this.last_canvas_mouse = None;
                    }
                    return;
                }
                let curr_x = event.position.x / px(1.0);
                let curr_y = event.position.y / px(1.0);
                // Viewport Shape tool drag preview
                if let Some(sdrag) = &mut this.shape_drag {
                    let frame_org = frame_origin_or_center(
                        this.frame_origin,
                        this.viewport_px,
                        this.viewport_origin,
                        this.canvas_px,
                    );
                    let (fox, foy) = frame_org.unwrap_or((0.0, 0.0));
                    let (cw, ch) = {
                        let s = this.state.read(cx);
                        match s.active_composition() {
                            Some(c) => (c.width as f32, c.height as f32),
                            None => (1920.0, 1080.0),
                        }
                    };
                    let fit_here = canvas_scale(this.viewport_px, this.zoom_factor, cw, ch);
                    let cmx = (curr_x - fox) / fit_here - cw / 2.0;
                    let cmy = (curr_y - foy) / fit_here - ch / 2.0;
                    sdrag.current_comp = Vec2::new(cmx, cmy);
                    cx.notify();
                    return;
                }
                // Path Editor mask drags win over everything (nodes map
                // through the cheap matrix path, no scene eval per move).
                if let Some(mdrag) = this.mask_drag.clone() {
                    let frame_org = frame_origin_or_center(
                        this.frame_origin,
                        this.viewport_px,
                        this.viewport_origin,
                        this.canvas_px,
                    );
                    let (fox, foy) = frame_org.unwrap_or((0.0, 0.0));
                    let (cw, ch) = {
                        let s = this.state.read(cx);
                        match s.active_composition() {
                            Some(c) => (c.width as f32, c.height as f32),
                            None => (1920.0, 1080.0),
                        }
                    };
                    // Same scale the overlay rendered with (fit * zoom):
                    // anything else offsets the commit from the cursor.
                    let fit_here = canvas_scale(this.viewport_px, this.zoom_factor, cw, ch);
                    let cmx = (curr_x - fox) / fit_here - cw / 2.0 - mdrag.grab_offset.0;
                    let cmy = (curr_y - foy) / fit_here - ch / 2.0 - mdrag.grab_offset.1;
                    let st = this.state.clone();
                    let local = st.read(cx).comp_to_layer_local(&mdrag.layer_id, Vec2::new(cmx, cmy));
                    if let Some(loc) = local {
                        let ok = match mdrag.kind {
                            MaskDragKind::Point => st
                                .update(cx, |s, cx| {
                                    let r = s.move_mask_point_live(
                                        &mdrag.layer_id,
                                        &mdrag.mask_id,
                                        mdrag.index,
                                        loc,
                                    );
                                    cx.notify();
                                    r.is_ok()
                                }),
                            MaskDragKind::InHandle => st.update(cx, |s, cx| {
                                let r = if event.modifiers.alt {
                                    s.move_mask_handle_live_break(
                                        &mdrag.layer_id,
                                        &mdrag.mask_id,
                                        mdrag.index,
                                        true,
                                        loc,
                                    )
                                } else {
                                    s.move_mask_handle_live(
                                        &mdrag.layer_id,
                                        &mdrag.mask_id,
                                        mdrag.index,
                                        true,
                                        loc,
                                    )
                                };
                                cx.notify();
                                r.is_ok()
                            }),
                            MaskDragKind::OutHandle => st.update(cx, |s, cx| {
                                let r = if event.modifiers.alt {
                                    s.move_mask_handle_live_break(
                                        &mdrag.layer_id,
                                        &mdrag.mask_id,
                                        mdrag.index,
                                        false,
                                        loc,
                                    )
                                } else {
                                    s.move_mask_handle_live(
                                        &mdrag.layer_id,
                                        &mdrag.mask_id,
                                        mdrag.index,
                                        false,
                                        loc,
                                    )
                                };
                                cx.notify();
                                r.is_ok()
                            }),
                        };
                        if ok {
                            this.mask_down_moved = true;
                        }
                    }
                    return;
                }
                // Warp lattice pin drags (same grab-offset + layer-local
                // mapping as mask drags; offset is tip minus rest base).
                if let Some(wdrag) = this.warp_drag.clone() {
                    let frame_org = frame_origin_or_center(
                        this.frame_origin,
                        this.viewport_px,
                        this.viewport_origin,
                        this.canvas_px,
                    );
                    let (fox, foy) = frame_org.unwrap_or((0.0, 0.0));
                    let (cw, ch) = {
                        let s = this.state.read(cx);
                        match s.active_composition() {
                            Some(c) => (c.width as f32, c.height as f32),
                            None => (1920.0, 1080.0),
                        }
                    };
                    let fit_here = canvas_scale(this.viewport_px, this.zoom_factor, cw, ch);
                    let cmx = (curr_x - fox) / fit_here - cw / 2.0 - wdrag.grab_offset.0;
                    let cmy = (curr_y - foy) / fit_here - ch / 2.0 - wdrag.grab_offset.1;
                    let st = this.state.clone();
                    if let Some(loc) =
                        st.read(cx).comp_to_layer_local(&wdrag.layer_id, Vec2::new(cmx, cmy))
                    {
                        st.update(cx, |s, cx| {
                            let _ = s.move_warp_pin_live(
                                &wdrag.layer_id,
                                &wdrag.effect_id,
                                wdrag.pin_index,
                                loc.x - wdrag.base.x,
                                loc.y - wdrag.base.y,
                            );
                            cx.notify();
                        });
                    }
                    return;
                }
                // Corner-pin drags (same grab-offset + layer-local mapping
                // as warp drags; layer-local maps to unit uv via the grab
                // box, then commits through move_stock_param_live).
                if let Some(cdrag) = this.corner_drag.clone() {
                    let frame_org = frame_origin_or_center(
                        this.frame_origin,
                        this.viewport_px,
                        this.viewport_origin,
                        this.canvas_px,
                    );
                    let (fox, foy) = frame_org.unwrap_or((0.0, 0.0));
                    let (cw, ch) = {
                        let s = this.state.read(cx);
                        match s.active_composition() {
                            Some(c) => (c.width as f32, c.height as f32),
                            None => (1920.0, 1080.0),
                        }
                    };
                    let fit_here = canvas_scale(this.viewport_px, this.zoom_factor, cw, ch);
                    let cmx = (curr_x - fox) / fit_here - cw / 2.0 - cdrag.grab_offset.0;
                    let cmy = (curr_y - foy) / fit_here - ch / 2.0 - cdrag.grab_offset.1;
                    let st = this.state.clone();
                    if let Some(loc) =
                        st.read(cx).comp_to_layer_local(&cdrag.layer_id, Vec2::new(cmx, cmy))
                    {
                        let (bw, bh) = (cdrag.size.x.max(1.0), cdrag.size.y.max(1.0));
                        let u = (loc.x - cdrag.origin.x) / bw;
                        let v = (loc.y - cdrag.origin.y) / bh;
                        let (nx, ny, _, _) = CORNER_PIN_PARAMS[cdrag.corner.min(3)];
                        st.update(cx, |s, cx| {
                            let _ = s.move_stock_param_live(
                                &cdrag.layer_id,
                                &cdrag.effect_id,
                                nx,
                                u,
                            );
                            let _ = s.move_stock_param_live(
                                &cdrag.layer_id,
                                &cdrag.effect_id,
                                ny,
                                v,
                            );
                            cx.notify();
                        });
                    }
                    return;
                }
                // Puppet-pin drags (same grab-offset + layer-local mapping
                // as warp drags; the offset is tip minus rest content pos).
                if let Some(pdrag) = this.puppet_drag.clone() {
                    let frame_org = frame_origin_or_center(
                        this.frame_origin,
                        this.viewport_px,
                        this.viewport_origin,
                        this.canvas_px,
                    );
                    let (fox, foy) = frame_org.unwrap_or((0.0, 0.0));
                    let (cw, ch) = {
                        let s = this.state.read(cx);
                        match s.active_composition() {
                            Some(c) => (c.width as f32, c.height as f32),
                            None => (1920.0, 1080.0),
                        }
                    };
                    let fit_here = canvas_scale(this.viewport_px, this.zoom_factor, cw, ch);
                    let cmx = (curr_x - fox) / fit_here - cw / 2.0 - pdrag.grab_offset.0;
                    let cmy = (curr_y - foy) / fit_here - ch / 2.0 - pdrag.grab_offset.1;
                    let st = this.state.clone();
                    if let Some(loc) =
                        st.read(cx).comp_to_layer_local(&pdrag.layer_id, Vec2::new(cmx, cmy))
                    {
                        st.update(cx, |s, cx| {
                            let _ = s.move_puppet_pin_live(
                                &pdrag.layer_id,
                                &pdrag.effect_id,
                                pdrag.pin_index,
                                loc.x - pdrag.origin.x - pdrag.rest.x,
                                loc.y - pdrag.origin.y - pdrag.rest.y,
                            );
                            cx.notify();
                        });
                    }
                    return;
                }
                // Transform-gizmo drags win over canvas drags.
                if let Some(drag) = this.gizmo_drag.clone() {
                    // Window px -> composition px via the measured frame.
                    let frame_org = frame_origin_or_center(
                        this.frame_origin,
                        this.viewport_px,
                        this.viewport_origin,
                        this.canvas_px,
                    );
                    let (fox, foy) = frame_org.unwrap_or((0.0, 0.0));
                    // Re-derive the uniform scale from the live composition
                    // so stale renders never skew a drag (fit * zoom, as
                    // rendered — a zoom-less fit offsets commits by 1/zoom).
                    let (cw, ch) = {
                        let s = this.state.read(cx);
                        match s.active_composition() {
                            Some(c) => (c.width as f32, c.height as f32),
                            None => (1920.0, 1080.0),
                        }
                    };
                    let fit_here = canvas_scale(this.viewport_px, this.zoom_factor, cw, ch);
                    let cmx = (curr_x - fox) / fit_here - cw / 2.0;
                    let cmy = (curr_y - foy) / fit_here - ch / 2.0;
                    let st = this.state.clone();
                    match drag {
                        ViewerGizmoDrag::Translate { layer_id, start_comp, start_pos } => {
                            let dx = cmx - start_comp.x;
                            let dy = cmy - start_comp.y;
                            st.update(cx, |s, cx| {
                                s.preview_fast = true;
                                s.set_layer_position(
                                    &layer_id,
                                    Vec2::new(start_pos.x + dx, start_pos.y + dy),
                                );
                                cx.notify();
                            });
                        }
                        ViewerGizmoDrag::Rotate { layer_id, start_rot, start_angle } => {
                            // Cached drag frame: anchor world from the cheap
                            // matrix path, no full scene evaluation per move.
                            let anchor_world = st.read(cx).layer_drag_frame(&layer_id).map(|(world, anchor)| {
                                world.transform_point(anchor)
                            });
                            if let Some(aw) = anchor_world {
                                let ang = (cmy - aw.y).atan2(cmx - aw.x);
                                let delta_deg = (ang - start_angle).to_degrees();
                                st.update(cx, |s, cx| {
                                    s.preview_fast = true;
                                    s.set_layer_rotation(&layer_id, start_rot + delta_deg);
                                    cx.notify();
                                });
                            }
                        }
                        ViewerGizmoDrag::Scale { layer_id, uniform, use_x, use_y, start_scale, start_local, anchor_local, start_world_inv } => {
                            let local = start_world_inv.map(|inv| inv.transform_point(Vec2::new(cmx, cmy))).or_else(|| {
                                st.read(cx).layer_drag_frame(&layer_id).and_then(|(world, _)| {
                                    world.transform_point_inverse(Vec2::new(cmx, cmy))
                                })
                            });
                            if let Some(loc) = local {
                                let denom_x = (start_local.x - anchor_local.x).abs().max(1.0);
                                let denom_y = (start_local.y - anchor_local.y).abs().max(1.0);
                                let mut rx = (loc.x - anchor_local.x) / denom_x;
                                let mut ry = (loc.y - anchor_local.y) / denom_y;
                                // Dragging across the pivot flips sign; keep
                                // magnitude motion smooth by sign of start side.
                                if (start_local.x - anchor_local.x) < 0.0 {
                                    rx = -rx;
                                }
                                if (start_local.y - anchor_local.y) < 0.0 {
                                    ry = -ry;
                                }
                                let (mut nx, mut ny) = (start_scale.x * rx.max(0.01), start_scale.y * ry.max(0.01));
                                if uniform {
                                    let r = ((rx.max(0.01) + ry.max(0.01)) / 2.0).max(0.01);
                                    nx = start_scale.x * r;
                                    ny = start_scale.y * r;
                                }
                                if !use_x {
                                    nx = start_scale.x;
                                }
                                if !use_y {
                                    ny = start_scale.y;
                                }
                                st.update(cx, |s, cx| {
                                    s.preview_fast = true;
                                    s.set_layer_scale(&layer_id, nx, ny);
                                    cx.notify();
                                });
                            }
                        }
                        ViewerGizmoDrag::Anchor { layer_id, start_local } => {
                            let local = st.read(cx).layer_drag_frame(&layer_id).and_then(|(world, _)| {
                                world.transform_point_inverse(Vec2::new(cmx, cmy))
                            });
                            if let Some(loc) = local {
                                let d = Vec2::new(loc.x - start_local.x, loc.y - start_local.y);
                                st.update(cx, |s, cx| {
                                    s.preview_fast = true;
                                    s.move_layer_anchor(&layer_id, d);
                                    cx.notify();
                                });
                            }
                        }
                    }
                    return;
                }
                if let (true, Some((last_x, last_y))) = (this.is_dragging_canvas, this.last_canvas_mouse) {
                    let dx = curr_x - last_x;
                    let dy = curr_y - last_y;
                    if dx.abs() < 0.25 && dy.abs() < 0.25 {
                        return;
                    }
                    let active_tool = this.state.read(cx).active_tool;
                    // Composition-aware factors (uniform fit scale): layers
                    // track the cursor 1:1 at any comp size or zoom.
                    let (cw2, ch2) = this
                        .state
                        .read(cx)
                        .active_composition()
                        .map(|c| (c.width as f32, c.height as f32))
                        .unwrap_or((1920.0, 1080.0));
                    let fit_here = this
                        .viewport_px
                        .map(|(vw, vh)| {
                            ((vw - 32.0) / cw2).min((vh - 32.0) / ch2).clamp(0.05, 4.0)
                        })
                        .unwrap_or(1.0);
                    if active_tool == EditorTool::Move {
                        let s = this.state.clone();
                        s.update(cx, |s, cx| {
                            s.preview_fast = true;
                            s.nudge_position(dx / fit_here, dy / fit_here);
                            cx.notify();
                        });
                        this.last_canvas_mouse = Some((curr_x, curr_y));
                    } else if active_tool == EditorTool::Rotate {
                        let s = this.state.clone();
                        s.update(cx, |s, cx| {
                            s.preview_fast = true;
                            s.nudge_rotation(dx * 0.5);
                            cx.notify();
                        });
                        this.last_canvas_mouse = Some((curr_x, curr_y));
                    }
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.is_dragging_canvas = false;
                this.last_canvas_mouse = None;
                this.gizmo_drag = None;
                this.warp_drag = None;
                this.corner_drag = None;
                this.puppet_drag = None;
                this.down_on_layer = false;
                // Finalize Shape tool drag (creates shape layer or shaped mask)
                if let Some(sdrag) = this.shape_drag.take() {
                    let min_x = sdrag.start_comp.x.min(sdrag.current_comp.x);
                    let max_x = sdrag.start_comp.x.max(sdrag.current_comp.x);
                    let min_y = sdrag.start_comp.y.min(sdrag.current_comp.y);
                    let max_y = sdrag.start_comp.y.max(sdrag.current_comp.y);
                    let drag_w = (max_x - min_x).max(10.0);
                    let drag_h = (max_y - min_y).max(10.0);
                    let center = Vec2::new((min_x + max_x) / 2.0, (min_y + max_y) / 2.0);
                    let s = this.state.clone();
                    s.update(cx, |s, cx| {
                        // Masks only support rectangle/ellipse kinds; path
                        // tools always create shape layers instead.
                        match sdrag.tool {
                            EditorTool::ShapeEllipse if sdrag.target_layer.is_some() => {
                                let lid = sdrag.target_layer.clone().unwrap();
                                let _ = s.add_shaped_mask_at(&lid, project::MaskShapeKind::Ellipse, Some(center), Some((drag_w, drag_h)));
                            }
                            EditorTool::ShapeRect if sdrag.target_layer.is_some() => {
                                let lid = sdrag.target_layer.clone().unwrap();
                                let _ = s.add_shaped_mask_at(&lid, project::MaskShapeKind::Rectangle, Some(center), Some((drag_w, drag_h)));
                            }
                            EditorTool::ShapeRect => {
                                let _ = s.add_rectangle_shape_layer(drag_w, drag_h, Some(center));
                            }
                            EditorTool::ShapeEllipse => {
                                let _ = s.add_ellipse_shape_layer(drag_w, drag_h, Some(center));
                            }
                            tool => {
                                let r = drag_w.min(drag_h) / 2.0;
                                let path = match tool {
                                    EditorTool::ShapeTriangle => project::Path::triangle(center.x, center.y, r),
                                    EditorTool::ShapeStar => project::Path::star(center.x, center.y, r, r * 0.5, 5),
                                    _ => project::Path::polygon(center.x, center.y, r, 6),
                                };
                                let name = match tool {
                                    EditorTool::ShapeTriangle => "Triangle Shape",
                                    EditorTool::ShapeStar => "Star Shape",
                                    _ => "Polygon Shape",
                                };
                                let _ = s.add_path_shape_layer(name, path, Some(center));
                            }
                        }
                        s.preview_fast = false;
                        cx.notify();
                    });
                    return;
                }
                // Mask node click without drag cycles the node kind
                // (Corner → Smooth → Symmetric → Auto).
                if let Some(mdrag) = this.mask_drag.take() {
                    let moved = std::mem::replace(&mut this.mask_down_moved, false);
                    if !moved && mdrag.kind == MaskDragKind::Point {
                        let s = this.state.clone();
                        s.update(cx, |s, cx| {
                            let _ = s.cycle_mask_point_kind(
                                &mdrag.layer_id,
                                &mdrag.mask_id,
                                mdrag.index,
                            );
                            cx.notify();
                        });
                    }
                }
                // Empty-canvas click with the Move tool deselects (the Move
                // tool never drags from empty space).
                if this.empty_down.take().is_some() {
                    let s = this.state.clone();
                    s.update(cx, |s, cx| {
                        if s.active_tool == EditorTool::Move {
                            s.select_layer(None);
                        }
                        s.preview_fast = false;
                        cx.notify();
                    });
                } else {
                    let s = this.state.clone();
                    s.update(cx, |s, cx| {
                        s.preview_fast = false;
                        cx.notify();
                    });
                }
            }))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.is_dragging_canvas = false;
                this.last_canvas_mouse = None;
                this.gizmo_drag = None;
                this.mask_drag = None;
                this.warp_drag = None;
                this.corner_drag = None;
                this.puppet_drag = None;
                this.shape_drag = None;
                this.mask_down_moved = false;
                this.down_on_layer = false;
                this.empty_down = None;
                let s = this.state.clone();
                s.update(cx, |s, cx| {
                    s.preview_fast = false;
                    cx.notify();
                });
            }))
            // Viewport header / controls (Stitch compositor chrome).
            .child(
                h_flex()
                    .px_3()
                    .py_1p5()
                    .border_b_1()
                    .border_color(ae::border())
                    .bg(ae::panel())
                    .items_center()
                    .justify_between()
                    .overflow_hidden()
                    .text_xs()
                    .text_color(ae::text())
                    .child(
                        h_flex()
                            .gap_2p5()
                            .items_center()
                            .min_w_0()
                            .flex_1()
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(ae::bg())
                                    .border_1()
                                    .border_color(ae::border())
                                    .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(ae::accent()))
                                    .child(div().font_semibold().truncate().child(format!("{comp_name} / Active Camera"))),
                            )
                            .child(
                                div()
                                    .text_color(ae::dim())
                                    .flex_none()
                                    .child(comp_res),
                            )
                            .child(
                                div()
                                    .text_color(ae::dim())
                                    .flex_none()
                                    .child(comp_fps),
                            ),
                    )
                    .child({
                        let p_zoom_reset = cx.entity().clone();
                        let s_qual = self.state.clone();
                        let zoom_label = match self.zoom_factor {
                            None => "100% (Fit)".to_string(),
                            Some(z) => format!("{:.0}% (Fit)", z * 100.0),
                        };
                        let cur_q = state.preview_quality;
                        let next_q = match cur_q {
                            crate::state::PreviewQuality::Full => crate::state::PreviewQuality::Half,
                            crate::state::PreviewQuality::Half => crate::state::PreviewQuality::Quarter,
                            crate::state::PreviewQuality::Quarter => crate::state::PreviewQuality::Auto,
                            crate::state::PreviewQuality::Auto => crate::state::PreviewQuality::Full,
                        };
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_none()
                            .child(
                                div()
                                    .id("viewer_zoom_reset_btn")
                                    .test_support()
                                    .cursor_pointer()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(ae::control())
                                    .border_1()
                                    .border_color(ae::border())
                                    .text_color(ae::text())
                                    .hover(|s| s.bg(ae::hover()).border_color(ae::accent()))
                                    .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                        p_zoom_reset.update(cx, |this, cx| {
                                            this.zoom_factor = if this.zoom_factor.is_some() { None } else { Some(1.5) };
                                            cx.notify();
                                        });
                                    })
                                    .child(zoom_label),
                            )
                            .child(
                                div()
                                    .id("viewer_quality_cycle_btn")
                                    .test_support()
                                    .cursor_pointer()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(ae::control())
                                    .border_1()
                                    .border_color(ae::border())
                                    .text_color(ae::accent())
                                    .hover(|s| s.bg(ae::hover()))
                                    .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                        s_qual.update(cx, |s, cx| {
                                            s.set_preview_quality(next_q);
                                            cx.notify();
                                        });
                                    })
                                    .child(format!("Res: {}", cur_q.label())),
                            )
                    }),
            )
            // Composition Canvas area (single tool home: the top toolbar)
            .child(
                h_flex()
                    .id("composition_viewer")
                    .test_support()
                    .flex_1()
                    .size_full()
                    .child(
                        v_flex()
                            .id("canvas_viewport_wrap")
                            .test_support()
                            .flex_1()
                            .size_full()
                            .bg(ae::bg())
                            .items_center()
                            .justify_center()
                            .p_4()
                            .overflow_hidden()
                            .on_prepaint({
                                let p_measure = cx.entity().clone();
                                move |bounds, _window, cx| {
                                    let w = bounds.size.width / px(1.0);
                                    let h = bounds.size.height / px(1.0);
                                    let ox = bounds.origin.x / px(1.0);
                                    let oy = bounds.origin.y / px(1.0);
                                    p_measure.update(cx, |this, cx| {
                                        let size_changed = match this.viewport_px {
                                            Some((ow, oh)) => (ow - w).abs() > 1.0 || (oh - h).abs() > 1.0,
                                            None => true,
                                        };
                                        this.viewport_px = Some((w, h));
                                        this.viewport_origin = Some((ox, oy));
                                        if size_changed {
                                            cx.notify();
                                        }
                                    });
                                }
                            })
                            .child({
                                // Transparency checker (preview only — export
                                // buffers stay clean), painted first so all
                                // layers composite over it.
                                let checker_el: Option<AnyElement> =
                                    if bg_color.a < 0.999 {
                                        let (ck_w, ck_h) = (
                                            canvas_w.ceil().max(1.0) as u32,
                                            canvas_h.ceil().max(1.0) as u32,
                                        );
                                        let fresh = self
                                            .transparency_checker
                                            .as_ref()
                                            .is_none_or(|(w, h, _)| *w != ck_w || *h != ck_h);
                                        if fresh {
                                            let cell = 16u32;
                                            let mut img = image::RgbaImage::new(ck_w, ck_h);
                                            for (x, y, p) in img.enumerate_pixels_mut() {
                                                let on = (x / cell + y / cell) & 1 == 0;
                                                let g = if on { 41u8 } else { 28u8 };
                                                *p = image::Rgba([g, g, g, 255]);
                                            }
                                            self.transparency_checker = Some((
                                                ck_w,
                                                ck_h,
                                                std::sync::Arc::new(gpui::RenderImage::new(vec![
                                                    image::Frame::new(img),
                                                ])),
                                            ));
                                        }
                                        let checker = self
                                            .transparency_checker
                                            .as_ref()
                                            .map(|(_, _, im)| im.clone());
                                        checker.map(|im| {
                                            gpui::img(im)
                                                .id("transparency_checker")
                                                .test_support()
                                                .absolute()
                                                .left(px(0.0))
                                                .top(px(0.0))
                                                .w(px(canvas_w))
                                                .h(px(canvas_h))
                                                .into_any_element()
                                        })
                                    } else {
                                        None
                                    };
                                let mut canvas_frame = div()
                                    .id("canvas_viewport_frame")
                                    .test_support()
                                    .w(px(canvas_w))
                                    .h(px(canvas_h))
                                    .border_2()
                                    .border_color(cx.theme().border)
                                    .bg(if bg_color.a < 0.999 {
                                        Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }
                                    } else {
                                        bg_color
                                    })
                                    .rounded_sm()
                                    .relative()
                                    .overflow_hidden()
                                    .on_prepaint({
                                        let p_frame = cx.entity().clone();
                                        move |bounds, _window, cx| {
                                            let ox = bounds.origin.x / px(1.0);
                                            let oy = bounds.origin.y / px(1.0);
                                            p_frame.update(cx, |this, _cx| {
                                                this.frame_origin = Some((ox, oy));
                                            });
                                        }
                                    })
                                    .on_mouse_down(MouseButton::Left, {
                                        let p_drag = cx.entity().clone();
                                        let s_tool = self.state.clone();
                                        // Captured scale + frame origin map window px to comp px
                                        // exactly (no hardcoded 1920/512 factors, no missing
                                        // panel offset): click-to-place and drags stay correct
                                        // for any composition size, zoom, and window layout.
                                        // This is fit * zoom (the rendered canvas scale), not
                                        // the bare fit — a zoom-less fit misplaces picks by
                                        // 1/zoom.
                                        let fit_pick = current_scale;
                                        let comp_pw = comp_w;
                                        let comp_ph = comp_h;
                                        move |event, _window, cx| {
                                            // Gizmo/effect handles set their own drag first (they
                                            // bubble through here); never start a canvas op or re-pick.
                                            // (Without this, pressing an effect dot near a box edge
                                            // can re-pick the background on float dust and steal
                                            // selection mid-drag.)
                                            if p_drag.read(cx).gizmo_drag.is_some()
                                                || p_drag.read(cx).mask_drag.is_some()
                                                || p_drag.read(cx).warp_drag.is_some()
                                                || p_drag.read(cx).corner_drag.is_some()
                                                || p_drag.read(cx).puppet_drag.is_some()
                                            {
                                                p_drag.update(cx, |this, cx| {
                                                    this.down_on_layer = false;
                                                    this.empty_down = None;
                                                    cx.notify();
                                                });
                                                return;
                                            }
                                            let curr_x = event.position.x / px(1.0);
                                            let curr_y = event.position.y / px(1.0);
                                            // Move/Rotate drags start ONLY on a layer body
                                            // (flagged by the shell handler above). Empty
                                            // presses just record for click-deselect.
                                            let mut on_layer = p_drag.read(cx).down_on_layer;
                                            let active_tool = s_tool.read(cx).active_tool;
                                            let (fox, foy) = frame_org.unwrap_or((curr_x - canvas_w / 2.0, curr_y - canvas_h / 2.0));
                                            let comp_x = (curr_x - fox) / fit_pick - comp_pw / 2.0;
                                            let comp_y = (curr_y - foy) / fit_pick - comp_ph / 2.0;
                                            // Deterministic topmost pick: sibling
                                            // hit-test order has sent presses to
                                            // covered layers (e.g. background)
                                            // instead of the visible top one.
                                            // The pick wins for the Move tool ONLY when NOT actively
                                            // editing a mask/curve on the selected layer.
                                            let is_mask_or_pen = s_tool.read(cx).active_mask_edit.is_some()
                                                || p_drag.read(cx).mask_edit_point.is_some()
                                                || active_tool == EditorTool::Pen
                                                || active_tool.is_shape_tool();
                                            if active_tool == EditorTool::Move && !is_mask_or_pen {
                                                if let Some(picked) = p_drag.read(cx).pick_top_at(comp_x, comp_y) {
                                                    on_layer = true;
                                                    s_tool.update(cx, |s, cx| {
                                                        s.select_layer(Some(picked));
                                                        cx.notify();
                                                    });
                                                }
                                            }
                                            // Double-click a Puppet layer with the Move
                                            // tool: drop a pin at the cursor instead of
                                            // starting a drag (AE pin-placing). Skipped
                                            // while a pin dot drag is active.
                                            let mut puppet_placed = false;
                                            if active_tool == EditorTool::Move
                                                && !is_mask_or_pen
                                                && p_drag.read(cx).puppet_drag.is_none()
                                            {
                                                p_drag.update(cx, |this, cx| {
                                                    puppet_placed = this.puppet_double_click_at(
                                                        comp_x, comp_y, curr_x, curr_y, cx,
                                                    );
                                                });
                                            }
                                            p_drag.update(cx, |this, cx| {
                                                this.down_on_layer = false;
                                                if on_layer && !puppet_placed {
                                                    this.is_dragging_canvas = true;
                                                    this.last_canvas_mouse = Some((curr_x, curr_y));
                                                    this.empty_down = None;
                                                } else if !puppet_placed {
                                                    this.is_dragging_canvas = false;
                                                    this.last_canvas_mouse = None;
                                                    this.empty_down = Some((curr_x, curr_y));
                                                }
                                                cx.notify();
                                            });
                                            s_tool.update(cx, |s, cx| {
                                                // Gesture start: one undo step per drag/create
                                                // (a placed pin already checkpointed).
                                                if !puppet_placed {
                                                    s.checkpoint();
                                                }
                                                if on_layer && !puppet_placed {
                                                    s.preview_fast = true;
                                                }
                                                cx.notify();
                                            });
                                            match active_tool {
                                                EditorTool::Text => {
                                                    // Select the topmost text
                                                    // layer under the cursor
                                                    // for editing; only empty
                                                    // space creates a layer.
                                                    let pick = p_drag.read(cx).pick_top_at(comp_x, comp_y);
                                                    s_tool.update(cx, |s, cx| {
                                                        let _ = s.text_press_at(Vec2::new(comp_x, comp_y), pick);
                                                        cx.notify();
                                                    });
                                                }
                                                tool if tool.is_shape_tool() => {
                                                    let target_layer = s_tool.read(cx).selected_layer_id.clone();
                                                    p_drag.update(cx, |this, cx| {
                                                        this.shape_drag = Some(ShapeDragState {
                                                            start_comp: Vec2::new(comp_x, comp_y),
                                                            current_comp: Vec2::new(comp_x, comp_y),
                                                            target_layer,
                                                            tool,
                                                        });
                                                        cx.notify();
                                                    });
                                                }
                                                EditorTool::Pen => {
                                                    // In After Effects, when a layer is selected, the Pen
                                                    // tool draws and edits a mask on it by default.
                                                    let pick = p_drag.read(cx).pick_top_at(comp_x, comp_y);
                                                    let mut armed_drag: Option<(String, String, usize)> = None;
                                                    s_tool.update(cx, |s, cx| {
                                                        let sel = s.selected_layer_id.clone();
                                                        let is_path_shape = sel.as_deref().and_then(|id| s.active_composition()?.get_layer(id)).map(|l| matches!(&l.source, LayerSource::Shape { shape_type: ShapeType::Path { .. } })).unwrap_or(false);
                                                        let target_pick = if s.active_mask_edit.is_some() || is_path_shape {
                                                            pick
                                                        } else {
                                                            pick.or(sel)
                                                        };
                                                        if let Ok(lid) = s.pen_press_at(Vec2::new(comp_x, comp_y), target_pick) {
                                                            if let Some((active_lid, active_mid)) = s.active_mask_edit.clone() {
                                                                if active_lid == lid {
                                                                    if let Some(m) = s.active_composition().and_then(|c| c.get_layer(&lid)).and_then(|l| l.get_mask(&active_mid)) {
                                                                        let idx = m.path.value.points.len().saturating_sub(1);
                                                                        armed_drag = Some((active_lid, active_mid, idx));
                                                                    }
                                                                }
                                                            }
                                                        }
                                                        cx.notify();
                                                    });
                                                    if let Some((lid, mid, idx)) = armed_drag {
                                                        p_drag.update(cx, |this, _cx| {
                                                            this.mask_drag = Some(MaskDrag {
                                                                layer_id: lid,
                                                                mask_id: mid,
                                                                index: idx,
                                                                kind: MaskDragKind::InHandle,
                                                                // Fresh point was just placed at the
                                                                // cursor: no grab offset.
                                                                grab_offset: (0.0, 0.0),
                                                            });
                                                            this.mask_edit_point = Some(idx);
                                                            this.mask_down_moved = false;
                                                        });
                                                    }
                                                }
                                                EditorTool::Rotate => {
                                                    s_tool.update(cx, |s, cx| {
                                                        let step = s.tool_rotate_step;
                                                        s.nudge_rotation(step);
                                                        cx.notify();
                                                    });
                                                }
                _ => {}
            }
        }
                                    })
                                    .children(checker_el.into_iter().chain(rendered_layers));                                if self.overlays_enabled {
                                    canvas_frame = canvas_frame.children(gizmo_els);
                                }

                                if let Some(ref sdrag) = self.shape_drag {
                                    let s_min_x = sdrag.start_comp.x.min(sdrag.current_comp.x);
                                    let s_max_x = sdrag.start_comp.x.max(sdrag.current_comp.x);
                                    let s_min_y = sdrag.start_comp.y.min(sdrag.current_comp.y);
                                    let s_max_y = sdrag.start_comp.y.max(sdrag.current_comp.y);
                                    let s_w = (s_max_x - s_min_x).max(1.0);
                                    let s_h = (s_max_y - s_min_y).max(1.0);
                                    let c_x = (s_min_x + comp_w / 2.0) * current_scale;
                                    let c_y = (s_min_y + comp_h / 2.0) * current_scale;
                                    let c_w = s_w * current_scale;
                                    let c_h = s_h * current_scale;
                                    // Ellipse previews round; other shapes
                                    // preview their bounds marquee.
                                    let is_ellipse = sdrag.tool == EditorTool::ShapeEllipse;
                                    let is_mask = sdrag.target_layer.is_some() && matches!(sdrag.tool, EditorTool::ShapeRect | EditorTool::ShapeEllipse);
                                    let border_col = if is_mask {
                                        ae::mist() // amber for mask
                                    } else {
                                        ae::fog() // sky blue for shape layer
                                    };
                                    let mut preview_div = div()
                                        .id("shape_drag_preview")
                                        .test_support()
                                        .absolute()
                                        .left(px(c_x))
                                        .top(px(c_y))
                                        .w(px(c_w))
                                        .h(px(c_h))
                                        .border_2()
                                        .border_color(border_col);
                                    if is_ellipse {
                                        preview_div = preview_div.rounded_full();
                                    } else {
                                        preview_div = preview_div.rounded_xs();
                                    }
                                    canvas_frame = canvas_frame.child(preview_div);
                                }

                                let p_canvas_rclick = cx.entity().clone();
                                canvas_frame = canvas_frame.on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                                    let pos = event.position;
                                    p_canvas_rclick.update(cx, |this, cx| {
                                        this.open_context_menu(ViewerContextMenuTarget::Canvas, pos);
                                        cx.notify();
                                    });
                                });

                                if let Some(ref target) = self.context_menu {
                                    let s_menu = self.state.clone();
                                    let p_close = cx.entity().clone();

                                    let mut menu_items = v_flex().gap_0p5();

                                    match target {
                                        ViewerContextMenuTarget::Canvas => {
                                            menu_items = menu_items
                                                .child(
                                                    div()
                                                        .font_bold()
                                                        .text_xs()
                                                        .px_2()
                                                        .py_1()
                                                        .border_b_1()
                                                        .border_color(cx.theme().border)
                                                        .child("Composition Canvas"),
                                                )
                                                .child(menu_button("Zoom to 150%", cx, {
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        p.update(cx, |this, cx| {
                                                            this.zoom_factor = Some(1.5);
                                                            this.close_context_menu();
                                                            cx.notify();
                                                        });
                                                    }
                                                }))
                                                .child(menu_button("Zoom to Fit", cx, {
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        p.update(cx, |this, cx| {
                                                            this.zoom_factor = None;
                                                            this.close_context_menu();
                                                            cx.notify();
                                                        });
                                                    }
                                                }))
                                                .child(menu_button(
                                                    if self.overlays_enabled { "Disable Overlay / Gizmo" } else { "Enable Overlay / Gizmo" },
                                                    cx,
                                                    {
                                                        let p = p_close.clone();
                                                        move |cx| {
                                                            p.update(cx, |this, cx| {
                                                                this.overlays_enabled = !this.overlays_enabled;
                                                                this.close_context_menu();
                                                                cx.notify();
                                                            });
                                                        }
                                                    },
                                                ))
                                                .child(menu_button("New Text Layer", cx, {
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        s.update(cx, |s, cx| { let _ = s.add_text_layer("New Text Layer", None); cx.notify(); });
                                                        p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                    }
                                                }))
                                                .child(menu_button("New Rectangle Shape", cx, {
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        s.update(cx, |s, cx| { let _ = s.add_rectangle_shape_layer(300.0, 200.0, None); cx.notify(); });
                                                        p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                    }
                                                }))
                                                .child(menu_button("New Ellipse Shape", cx, {
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        s.update(cx, |s, cx| { let _ = s.add_ellipse_shape_layer(150.0, 150.0, None); cx.notify(); });
                                                        p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                    }
                                                }))
                                                .child(menu_button("New Solid Layer", cx, {
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        s.update(cx, |s, cx| { let _ = s.add_solid_layer("New Solid", Color::from_rgba_u8(245, 158, 11, 255), 0, 0); cx.notify(); });
                                                        p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                    }
                                                }))
                                                .child(menu_button("New Adjustment Layer", cx, {
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        s.update(cx, |s, cx| { let _ = s.add_adjustment_layer(None); cx.notify(); });
                                                        p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                    }
                                                }))
                                                .child(if s_menu.read(cx).layer_clipboard.is_some() {
                                                    menu_button("Paste Layer", cx, {
                                                        let s = s_menu.clone();
                                                        let p = p_close.clone();
                                                        move |cx| {
                                                            s.update(cx, |s, cx| { let _ = s.paste_copied_layer(); cx.notify(); });
                                                            p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                        }
                                                    })
                                                    .into_any_element()
                                                } else {
                                                    menu_button_disabled("Paste Layer", cx).into_any_element()
                                                });
                                        }
                                        ViewerContextMenuTarget::Layer(lid) => {
                                            let lid_del = lid.clone();
                                            let lid_dup = lid.clone();
                                            let lid_cpy = lid.clone();
                                            let lid_msk = lid.clone();
                                            let lid_rst = lid.clone();
                                            let lid_piv = lid.clone();
                                            let has_layer = s_menu.read(cx).layer_clipboard.is_some();

                                            menu_items = menu_items
                                                .child(
                                                    div()
                                                        .font_bold()
                                                        .text_xs()
                                                        .px_2()
                                                        .py_1()
                                                        .border_b_1()
                                                        .border_color(cx.theme().border)
                                                        .child(format!("Layer: {lid}")),
                                                )
                                                .child(menu_button("Delete Layer", cx, {
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        s.update(cx, |s, cx| { let _ = s.remove_layer_by_id(&lid_del); cx.notify(); });
                                                        p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                    }
                                                }))
                                                .child(menu_button("Duplicate Layer", cx, {
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        s.update(cx, |s, cx| { let _ = s.duplicate_layer(&lid_dup); cx.notify(); });
                                                        p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                    }
                                                }))
                                                .child(menu_button("Copy Layer", cx, {
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        s.update(cx, |s, cx| { let _ = s.copy_layer(&lid_cpy); cx.notify(); });
                                                        p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                    }
                                                }))
                                                .child(if has_layer {
                                                    menu_button("Paste Layer", cx, {
                                                        let s = s_menu.clone();
                                                        let p = p_close.clone();
                                                        move |cx| {
                                                            s.update(cx, |s, cx| { let _ = s.paste_copied_layer(); cx.notify(); });
                                                            p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                        }
                                                    })
                                                    .into_any_element()
                                                } else {
                                                    menu_button_disabled("Paste Layer", cx).into_any_element()
                                                })
                                                .child(menu_button("Add Mask", cx, {
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        s.update(cx, |s, cx| { let _ = s.add_mask_to_layer(&lid_msk); cx.notify(); });
                                                        p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                    }
                                                }))
                                                .child(menu_button("Reset Transform", cx, {
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        s.update(cx, |s, cx| { s.reset_layer_transform(&lid_rst); cx.notify(); });
                                                        p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                    }
                                                }))
                                                .child(menu_button("Center Pivot", cx, {
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        s.update(cx, |s, cx| { s.reset_layer_anchor_center(&lid_piv); cx.notify(); });
                                                        p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                    }
                                                }))
                                                .child(menu_button("Bring Forward", cx, {
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        s.update(cx, |s, cx| { let _ = s.move_selected_layer_up(); cx.notify(); });
                                                        p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                    }
                                                }))
                                                .child(menu_button("Send Backward", cx, {
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    move |cx| {
                                                        s.update(cx, |s, cx| { let _ = s.move_selected_layer_down(); cx.notify(); });
                                                        p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                    }
                                                }))
                                                .child({
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    let t = lid.clone();
                                                    div()
                                                        .id("viewer_ctx_key_playhead")
                                                        .test_support()
                                                        .cursor_pointer()
                                                        .px_2()
                                                        .py_1()
                                                        .rounded_sm()
                                                        .text_xs()
                                                        .hover(|s| s.bg(cx.theme().accent).text_color(cx.theme().accent_foreground))
                                                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                            s.update(cx, |s, cx| { s.add_keyframe_to_all_transforms_at_playhead(&t); cx.notify(); });
                                                            p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                        })
                                                        .child("Keyframe at Playhead")
                                                })
                                                .child({
                                                    let s = s_menu.clone();
                                                    let p = p_close.clone();
                                                    let t = lid.clone();
                                                    div()
                                                        .id("viewer_ctx_del_all_kf")
                                                        .test_support()
                                                        .cursor_pointer()
                                                        .px_2()
                                                        .py_1()
                                                        .rounded_sm()
                                                        .text_xs()
                                                        .hover(|s| s.bg(ae::danger()).text_color(ae::white()))
                                                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                            s.update(cx, |s, cx| { s.delete_all_keyframes_on_layer(&t); cx.notify(); });
                                                            p.update(cx, |this, cx| { this.close_context_menu(); cx.notify(); });
                                                        })
                                                        .child("Delete All Keyframes")
                                                });
                                        }
                                    }

                                    // Full transparent backdrop to auto-dismiss on outside click
                                    let p_dismiss_bg = cx.entity().clone();
                                    let p_dismiss_r = cx.entity().clone();
                                    canvas_frame = canvas_frame.child(deferred(
                                        Positioner::corner(Anchor::TopLeft, point(px(0.), px(0.)))
                                            .margin(px(0.))
                                            .child(
                                                div()
                                                    .id("viewer_context_menu_backdrop")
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
                                    ));

                                    // Cursor-anchored via deferred Positioner (viewport
                                    // clamped), not a fixed corner.
                                    let viewer_menu_pos = self.menu_pos.unwrap_or(point(px(10.), px(10.)));
                                    let p_viewer_out = cx.entity().clone();
                                    let viewer_menu_box = div()
                                        .id("viewer_context_menu")
                                        .test_support()
                                        .w(px(200.))
                                        .p_1()
                                        .bg(cx.theme().popover)
                                        .text_color(cx.theme().popover_foreground)
                                        .border_1()
                                        .border_color(cx.theme().border)
                                        .rounded_md()
                                        .shadow_lg()
                                        .on_mouse_down_out(move |_event, _window, cx| {
                                            p_viewer_out.update(cx, |this, cx| {
                                                this.close_context_menu();
                                                cx.notify();
                                            });
                                        })
                                        .child(menu_items);
                                    canvas_frame = canvas_frame.child(deferred(
                                        Positioner::corner(Anchor::TopLeft, viewer_menu_pos)
                                            .margin(px(8.))
                                            .occlude()
                                            .child(viewer_menu_box),
                                    ));
                                }

                                canvas_frame
                            })
                    )
            )
            // Status bar (AE comp viewer footer chrome).
            .child({
                self.last_frame_ms = render_t0.elapsed().as_secs_f32() * 1000.0;
                let ms = self.last_frame_ms;
                let layer_count = comp_opt.map(|c| c.layers.len()).unwrap_or(0);
                let solids_count = comp_opt
                    .map(|c| c.layers.iter().filter(|l| matches!(&l.source, LayerSource::Solid { .. })).count())
                    .unwrap_or(0);
                let audio_count = comp_opt
                    .map(|c| c.layers.iter().filter(|l| matches!(&l.source, LayerSource::Video { .. })).count())
                    .unwrap_or(0);
                let quality = state.preview_quality.label();
                let sel_name = state
                    .selected_layer_id
                    .as_ref()
                    .and_then(|id| comp_opt.and_then(|c| c.get_layer(id)))
                    .map(|l| l.name.clone())
                    .unwrap_or_else(|| "None".to_string());
                let fps_label = comp_opt.map(|c| format!("{:.2}", c.frame_rate)).unwrap_or_else(|| "—.——".to_string());
                // Effective raster divisor (Auto degrades while playing) +
                // measured viewport frame rate for the playback governor.
                let qdiv_here = state.preview_divisor().max(1);
                let qdiv_suffix = if qdiv_here > 1 {
                    format!(" (÷{qdiv_here})")
                } else {
                    String::new()
                };
                let fps = if ms > 0.0 { 1000.0 / ms } else { 0.0 };
                // Pen target hint so routing never surprises.
                let pen_hint = if state.active_tool == EditorTool::Pen {
                    match state.active_mask_edit.clone() {
                        Some((lid, mid)) => {
                            let name = state
                                .active_composition()
                                .and_then(|c| c.get_layer(&lid))
                                .and_then(|l| l.get_mask(&mid))
                                .map(|m| m.name.clone())
                                .unwrap_or(mid);
                            format!("Pen → mask '{name}' (Esc exits) · ")
                        }
                        None => String::new(),
                    }
                } else {
                    String::new()
                };
                h_flex()
                    .px_3()
                    .py_1()
                    .border_t_1()
                    .border_color(ae::border())
                    .bg(ae::panel())
                    .text_xs()
                    .text_color(ae::dim())
                    .justify_between()
                    .child(div().child(format!("Comp {layer_count} Solids {solids_count} Audio {audio_count}")))
                    .child(div().child(format!(
                        "{pen_hint}Layer: {sel_name}  FPS: {fps_label} (Realtime)"
                    )))
                    .child(div().child(format!(
                        "{quality}{qdiv_suffix} · {ms:.1} ms · {fps:.0} fps · GPU: {}",
                        if crate::raster::gpu_accelerated() { "ON" } else { "OFF" }
                    )))
            })
    }
}

impl BasePanel for CompositionViewerPanel {
    fn panel_name(&self) -> &'static str {
        "composition"
    }
}

impl Panel for CompositionViewerPanel {
    fn tab_name(&self, _cx: &App) -> Option<SharedString> {
        Some("Composition".into())
    }

    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        "Composition"
    }
}
