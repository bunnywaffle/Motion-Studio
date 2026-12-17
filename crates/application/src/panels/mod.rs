use gpui_kit::assets::IconName;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use crate::state::EditorState;

fn icon_box(icon: IconName) -> Div {
    div()
        .w(px(14.))
        .h(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .child(icon)
}

fn icon_box_color(icon: IconName, color: Rgba) -> Div {
    div()
        .w(px(14.))
        .h(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .text_color(color)
        .child(icon)
}

fn icon_box_size(icon: IconName, sz: f32) -> Div {
    div()
        .w(px(sz))
        .h(px(sz))
        .flex()
        .items_center()
        .justify_center()
        .child(icon)
}

/// After Effects workspace palette (dark flat chrome sampled from the AE
/// reference mockup). Used for panel chrome so every surface matches even
/// though the base kit theme stays untouched.
pub mod ae {
    use super::*;

    /// Deepest app background (timeline lanes, canvas letterbox void - pure dark).
    pub fn bg() -> Rgba {
        rgb(0x0b0b0d)
    }
    /// Raised panel surfaces (cards, headers, side rails - neutral charcoal).
    pub fn panel() -> Rgba {
        rgb(0x141417)
    }
    /// Controls / pills / wells.
    pub fn control() -> Rgba {
        rgb(0x1c1c20)
    }
    /// Hover / active highlight.
    pub fn hover() -> Rgba {
        rgb(0x27272c)
    }
    /// Hairline borders.
    pub fn border() -> Rgba {
        rgb(0x26262b)
    }
    /// Primary text.
    pub fn text() -> Rgba {
        rgb(0xe4e4e7)
    }
    /// Secondary / header text (muted).
    pub fn dim() -> Rgba {
        rgb(0x8e8e98)
    }
    /// Dimmed tertiary text.
    pub fn dimmed() -> Rgba {
        rgb(0x52525b)
    }
    /// Pro Blue selection & primary action accent.
    pub fn accent() -> Rgba {
        rgb(0x3b82f6)
    }
    /// Selected timeline row & span subtle slate-blue tint.
    pub fn span() -> Rgba {
        rgb(0x1c2432)
    }
    /// Autosaved / success emerald.
    pub fn green() -> Rgba {
        rgb(0x10b981)
    }
    /// Timecode readout Pro Blue.
    pub fn timecode() -> Rgba {
        rgb(0x60a5fa)
    }
    /// Keyframe diamond amber.
    pub fn amber() -> Rgba {
        rgb(0xf59e0b)
    }
    /// Pure white (text/icons on accent fills).
    pub fn white() -> Rgba {
        rgb(0xffffff)
    }
    /// Error / destructive red (the one saturated red in the chrome).
    pub fn danger() -> Rgba {
        rgb(0xef4444)
    }
    /// Deepest background (below `bg`).
    pub fn void() -> Rgba {
        rgb(0x09090b)
    }
    /// Mid gray for secondary text/icons (zinc-500).
    pub fn steel() -> Rgba {
        rgb(0x71717a)
    }
    /// Soft light gray (zinc-300).
    pub fn mist() -> Rgba {
        rgb(0xd4d4d8)
    }
    /// Near-white surface/text (zinc-50).
    pub fn paper() -> Rgba {
        rgb(0xfafafa)
    }
    /// Muted gray, a step lighter than `dim`.
    pub fn smoke() -> Rgba {
        rgb(0x8f8f99)
    }
    /// Lighter muted gray.
    pub fn haze() -> Rgba {
        rgb(0x9a9aa2)
    }
    /// Pale gray.
    pub fn fog() -> Rgba {
        rgb(0xb5b5bd)
    }
    /// Paler gray.
    pub fn pearl() -> Rgba {
        rgb(0xc9c9cf)
    }
    /// Border variant (kept distinct from `border` to avoid visual shifts).
    pub fn line2() -> Rgba {
        rgb(0x26262c)
    }
    /// Pale silver-gray.
    pub fn silver() -> Rgba {
        rgb(0xb2b2ba)
    }
    /// Repeated gray (exact hex kept; see theme sweep).
    pub fn onyx() -> Rgba {
        rgb(0x111114)
    }
    /// Repeated gray (exact hex kept; see theme sweep).
    pub fn graphite() -> Rgba {
        rgb(0x131316)
    }
    /// Repeated gray (exact hex kept; see theme sweep).
    pub fn gunmetal() -> Rgba {
        rgb(0x232326)
    }
    /// Repeated gray (exact hex kept; see theme sweep).
    pub fn iron() -> Rgba {
        rgb(0x1b1b1f)
    }
    /// Repeated gray (exact hex kept; see theme sweep).
    pub fn ash() -> Rgba {
        rgb(0xa3a3ab)
    }
    /// Repeated gray (exact hex kept; see theme sweep).
    pub fn crypt() -> Rgba {
        rgb(0x0f0f12)
    }
    /// Repeated gray (exact hex kept; see theme sweep).
    pub fn pewter() -> Rgba {
        rgb(0x1f1f24)
    }
    /// Repeated gray (exact hex kept; see theme sweep).
    pub fn dove() -> Rgba {
        rgb(0x6e6e76)
    }
    /// One-off tone (exact hex kept).
    pub fn c18181b() -> Rgba {
        rgb(0x18181b)
    }
    /// One-off tone (exact hex kept).
    pub fn c2b2b30() -> Rgba {
        rgb(0x2b2b30)
    }
    /// One-off tone (exact hex kept).
    pub fn c27272b() -> Rgba {
        rgb(0x27272b)
    }
    /// One-off tone (exact hex kept).
    pub fn c141416() -> Rgba {
        rgb(0x141416)
    }
    /// One-off tone (exact hex kept).
    pub fn c121214() -> Rgba {
        rgb(0x121214)
    }
    /// One-off tone (exact hex kept).
    pub fn c1a1a1e() -> Rgba {
        rgb(0x1a1a1e)
    }
    /// One-off tone (exact hex kept).
    pub fn c63636b() -> Rgba {
        rgb(0x63636b)
    }
    /// One-off tone (exact hex kept).
    pub fn c0e0e11() -> Rgba {
        rgb(0x0e0e11)
    }
    /// One-off tone (exact hex kept).
    pub fn c000000() -> Rgba {
        rgb(0x000000)
    }
    /// One-off tone (exact hex kept).
    pub fn c141414() -> Rgba {
        rgb(0x141414)
    }
    /// One-off tone (exact hex kept).
    pub fn c2e2e2e() -> Rgba {
        rgb(0x2e2e2e)
    }
    /// One-off tone (exact hex kept).
    pub fn c262626() -> Rgba {
        rgb(0x262626)
    }
    /// One-off tone (exact hex kept).
    pub fn c101013() -> Rgba {
        rgb(0x101013)
    }
    /// One-off tone (exact hex kept).
    pub fn c323238() -> Rgba {
        rgb(0x323238)
    }
    /// One-off tone (exact hex kept).
    pub fn c2563eb() -> Rgba {
        rgb(0x2563eb)
    }
    /// One-off tone (exact hex kept).
    pub fn c16161a() -> Rgba {
        rgb(0x16161a)
    }
    /// One-off tone (exact hex kept).
    pub fn c383840() -> Rgba {
        rgb(0x383840)
    }
    /// One-off tone (exact hex kept).
    pub fn cc4c4cc() -> Rgba {
        rgb(0xc4c4cc)
    }
    /// One-off tone (exact hex kept).
    pub fn c36363c() -> Rgba {
        rgb(0x36363c)
    }
}

fn step_button<F>(label: &'static str, cx: &App, on_click: F) -> impl IntoElement
where
    F: Fn(&mut App) + 'static,
{
    div()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .bg(cx.theme().muted)
        .hover(|s| s.bg(cx.theme().accent))
        .text_color(cx.theme().foreground)
        .text_xs()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
            on_click(cx);
        })
        .child(label)
}

fn menu_button<F>(label: &'static str, cx: &App, on_click: F) -> impl IntoElement
where
    F: Fn(&mut App) + 'static,
{
    div()
        .cursor_pointer()
        .px_2()
        .py_1()
        .rounded_sm()
        .text_xs()
        .hover(|st| {
            st.bg(cx.theme().accent)
                .text_color(cx.theme().accent_foreground)
        })
        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
            on_click(cx);
        })
        .child(label)
}

/// Disabled (empty-clipboard) menu row: same shape as [`menu_button`],
/// muted with no click handler.
fn menu_button_disabled(label: &'static str, cx: &App) -> impl IntoElement {
    div()
        .px_2()
        .py_1()
        .rounded_sm()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .cursor_not_allowed()
        .child(label)
}

/// Canonical `effect:{id}:{param}` graph/link path for a properties-panel
/// value key. Effect scrub keys carry a display multiplier
/// (`fx:{id}:{param}:{mult}`); the graph, links, and compositor all share
/// the multiplier-free `effect:` form.
pub(crate) fn effect_path_for_value_key(key: &str) -> String {
    if let Some(rest) = key.strip_prefix("fx:") {
        let mut parts = rest.split(':');
        match (parts.next(), parts.next()) {
            (Some(eid), Some(field)) => format!("effect:{eid}:{field}"),
            _ => key.to_string(),
        }
    } else {
        key.to_string()
    }
}

/// Viewport gizmo handle dot, centered on canvas-space `(x, y)`.
/// Note: no `.test_support()` wrapper here — it would hide the concrete
/// `Stateful<Div>` type that callers extend with children and handlers.
/// Call sites add `.test_support()` to their finished chains instead.
fn gizmo_dot(
    id: String,
    x: f32,
    y: f32,
    size: f32,
    fill: Rgba,
    border: Rgba,
    round: bool,
) -> Stateful<Div> {
    let mut d = div()
        .id(SharedString::from(id))
        .absolute()
        .left(px(x - size / 2.0))
        .top(px(y - size / 2.0))
        .w(px(size))
        .h(px(size))
        .bg(fill)
        .border_1()
        .border_color(border)
        .cursor_pointer();
    d = if round {
        d.rounded_full()
    } else {
        d.rounded_sm()
    };
    d
}

/// Window px -> composition px for gizmo drag starts (measured frame
/// origin + uniform fit; no hardcoded factors, no missing offsets).
fn gizmo_to_comp(
    mx: f32,
    my: f32,
    frame: Option<(f32, f32)>,
    fit: f32,
    cw: f32,
    ch: f32,
) -> (f32, f32) {
    let (fox, foy) = frame.unwrap_or((0.0, 0.0));
    ((mx - fox) / fit - cw / 2.0, (my - foy) / fit - ch / 2.0)
}

/// Uniform canvas scale (comp px -> canvas px): base viewport fit times
/// zoom, exactly as the render path computes it. Every drag path must use
/// this — recomputing a zoom-less fit in a handler offsets commits by
/// `1/zoom` (mask points jumping far from the cursor).
pub(crate) fn canvas_scale(
    viewport_px: Option<(f32, f32)>,
    zoom_factor: Option<f32>,
    cw: f32,
    ch: f32,
) -> f32 {
    let fit = viewport_px
        .map(|(vw, vh)| ((vw - 32.0) / cw).min((vh - 32.0) / ch).clamp(0.05, 4.0))
        .unwrap_or(1.0);
    (fit * zoom_factor.unwrap_or(1.0)).clamp(0.01, 10.0)
}

/// Frame origin with a centering fallback for pre-measure frames: the
/// wrap centers content, so origin = wrap origin + (wrap - canvas) / 2.
fn frame_origin_or_center(
    measured: Option<(f32, f32)>,
    viewport_px: Option<(f32, f32)>,
    viewport_origin: Option<(f32, f32)>,
    canvas_px: Option<(f32, f32)>,
) -> Option<(f32, f32)> {
    if measured.is_some() {
        return measured;
    }
    match (viewport_px, viewport_origin, canvas_px) {
        (Some((vw, vh)), Some((ox, oy)), Some((cw, ch))) => {
            Some((ox + (vw - cw) / 2.0, oy + (vh - ch) / 2.0))
        }
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectContextMenuTarget {
    BinBackground,
    Composition(String),
    Asset(String),
    Solid(String),
    Generator(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ProjectFilterType {
    All,
    Compositions,
    Footage,
    Solids,
    Generators,
}

#[allow(dead_code)]
impl ProjectFilterType {
    /// Tab id slug (`project_tab_{slug}`).
    const fn slug(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Compositions => "comps",
            Self::Footage => "media",
            Self::Solids => "solids",
            Self::Generators => "generators",
        }
    }

    /// Tab label.
    const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Compositions => "Comps",
            Self::Footage => "Media",
            Self::Solids => "Solids",
            Self::Generators => "Generators",
        }
    }
}

/// Project bin presentation: rows or thumbnail cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectViewMode {
    List,
    Grid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectSortMode {
    Name,
    Type,
    Size,
    FrameRate,
}

impl ProjectSortMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Type => "Type",
            Self::Size => "Size",
            Self::FrameRate => "Frame Rate",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Name => Self::Type,
            Self::Type => Self::Size,
            Self::Size => Self::FrameRate,
            Self::FrameRate => Self::Name,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectSelection {
    Composition(String),
    Asset(String),
    Solid(String),
    Adjustment(String),
    Generator(String),
}

pub(crate) fn format_file_size(bytes: u64) -> String {
    if bytes == 0 {
        return "—".to_string();
    }
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;

    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{} MB", bytes / MB)
    } else if bytes >= KB {
        format!("{} KB", bytes / KB)
    } else {
        format!("{} B", bytes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompPresetDef {
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration: f64,
}

pub const COMP_PRESET_DEFS: &[CompPresetDef] = &[
    CompPresetDef {
        name: "1080p FHD (1920 × 1080 @ 30fps)",
        width: 1920,
        height: 1080,
        fps: 30.0,
        duration: 10.0,
    },
    CompPresetDef {
        name: "1080p FHD (1920 × 1080 @ 60fps)",
        width: 1920,
        height: 1080,
        fps: 60.0,
        duration: 10.0,
    },
    CompPresetDef {
        name: "4K UHD (3840 × 2160 @ 30fps)",
        width: 3840,
        height: 2160,
        fps: 30.0,
        duration: 10.0,
    },
    CompPresetDef {
        name: "4K UHD (3840 × 2160 @ 60fps)",
        width: 3840,
        height: 2160,
        fps: 60.0,
        duration: 10.0,
    },
    CompPresetDef {
        name: "720p HD (1280 × 720 @ 30fps)",
        width: 1280,
        height: 720,
        fps: 30.0,
        duration: 10.0,
    },
    CompPresetDef {
        name: "2K QHD (2560 × 1440 @ 60fps)",
        width: 2560,
        height: 1440,
        fps: 60.0,
        duration: 10.0,
    },
    CompPresetDef {
        name: "Social Reel / Shorts 9:16 (1080 × 1920 @ 30fps)",
        width: 1080,
        height: 1920,
        fps: 30.0,
        duration: 15.0,
    },
    CompPresetDef {
        name: "Social Square 1:1 (1080 × 1080 @ 30fps)",
        width: 1080,
        height: 1080,
        fps: 30.0,
        duration: 10.0,
    },
    CompPresetDef {
        name: "Social Portrait 4:5 (1080 × 1350 @ 30fps)",
        width: 1080,
        height: 1350,
        fps: 30.0,
        duration: 10.0,
    },
    CompPresetDef {
        name: "Cinematic 2.39:1 (1920 × 804 @ 24fps)",
        width: 1920,
        height: 804,
        fps: 24.0,
        duration: 10.0,
    },
];

pub struct NewCompDialogInputs {
    pub name: Entity<InputState>,
    pub width: Entity<InputState>,
    pub height: Entity<InputState>,
    pub fps: Entity<InputState>,
    pub duration: Entity<InputState>,
}

pub mod effects;
pub mod plugins;
pub mod presets;
pub mod project_panel;
pub mod properties;
pub mod timeline;
pub mod viewer;

pub use self::effects::EffectsPanel;
pub use self::plugins::PluginsPanel;
pub use self::presets::PresetsPanel;
pub use self::project_panel::ProjectPanel;
pub use self::properties::PropertiesPanel;
pub use self::timeline::TimelinePanel;
pub use self::viewer::{CompositionPanel, CompositionViewerPanel};

// --- App Panels Container ---

#[derive(Clone)]
pub struct AppPanels {
    pub project: Entity<ProjectPanel>,
    pub composition: Entity<CompositionViewerPanel>,
    pub viewer: Entity<CompositionViewerPanel>,
    pub properties: Entity<PropertiesPanel>,
    pub effects: Entity<EffectsPanel>,
    pub presets: Entity<PresetsPanel>,
    pub plugins: Entity<PluginsPanel>,
    pub timeline: Entity<TimelinePanel>,
}

impl AppPanels {
    pub fn new(state: Entity<EditorState>, cx: &mut App) -> Self {
        let composition = cx.new(|cx| CompositionViewerPanel::new(state.clone(), cx));
        Self {
            project: cx.new(|cx| ProjectPanel::new(state.clone(), cx)),
            composition: composition.clone(),
            viewer: composition,
            properties: cx.new(|cx| PropertiesPanel::new(state.clone(), cx)),
            effects: cx.new(|cx| EffectsPanel::new_with_state(state.clone(), cx)),
            presets: cx.new(|cx| PresetsPanel::new(state.clone(), cx)),
            plugins: cx.new(|cx| PluginsPanel::new(state.clone(), cx)),
            timeline: cx.new(|cx| TimelinePanel::new(state, cx)),
        }
    }
}
#[cfg(test)]
pub(crate) use self::effects::effect_template_for;
#[cfg(test)]
pub(crate) use self::properties::stroke_editor_seed;
pub(crate) use self::properties::{
    effect_param_keyframe_controls, fx_swatch_row, scrub_field, CurveDrag, CurveTarget,
    GradientDrag, GradientTarget,
};
pub(crate) use self::timeline::{
    apply_blend_mode_option, apply_parent_option, apply_track_matte_option, font_style_index,
    font_weight_from_label, parent_candidates, sync_combo_selection, track_matte_index,
    track_matte_label, OverlayLeader,
};
pub(crate) use self::timeline::{draw_line_segment, OverlayCurve};
#[cfg(test)]
pub(crate) use self::timeline::{dropdown_above, ContextMenuTarget};
#[cfg(test)]
pub(crate) use self::viewer::ViewerContextMenuTarget;
pub(crate) use crate::color_editor::InspectorColorPicker;
