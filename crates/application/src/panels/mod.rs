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

/// Theme-aware workspace palette (dark/light + accent). Every panel reads
/// these tokens so a theme switch restyles the whole app, not just gpui-kit
/// components. `apply_stitch_theme` flips the active mode.
pub mod ae {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    static LIGHT: AtomicBool = AtomicBool::new(false);

    pub fn set_light(is_light: bool) {
        LIGHT.store(is_light, Ordering::Relaxed);
    }

    pub fn is_light() -> bool {
        LIGHT.load(Ordering::Relaxed)
    }

    fn pick(dark: u32, light: u32) -> Rgba {
        rgb(if is_light() { light } else { dark })
    }

    fn pick_u32(dark: u32, light: u32) -> u32 {
        if is_light() {
            light
        } else {
            dark
        }
    }

    /// Accent (dark, light) pair for a palette index in `state::ACCENT_NAMES`.
    fn accent_pair_for(index: usize) -> (u32, u32) {
        match index {
            1 => (0x8b5cf6, 0x6d28d9),
            2 => (0x10b981, 0x047857),
            3 => (0xf97316, 0xc2410c),
            4 => (0xef4444, 0xdc2626),
            5 => (0x06b6d4, 0x0e7490),
            6 => (0xec4899, 0xbe185d),
            7 => (0xf59e0b, 0xb45309),
            8 => (0x14b8a6, 0x0f766e),
            9 => (0x6366f1, 0x4338ca),
            10 => (0xf43f5e, 0xbe123c),
            11 => (0x84cc16, 0x4d7c0f),
            12 => (0x0ea5e9, 0x0284c7),
            13 => (0xd946ef, 0xa21caf),
            14 => (0x64748b, 0x475569),
            _ => (0x3b82f6, 0x2563eb),
        }
    }

    /// Accent (dark, light) pair for the accent chosen in Settings.
    fn accent_pair() -> (u32, u32) {
        accent_pair_for(crate::state::accent_index())
    }

    /// Swatch colour shown in Settings for palette entry `index`.
    pub fn accent_swatch(index: usize) -> Rgba {
        let (dark, light) = accent_pair_for(index);
        pick(dark, light)
    }

    pub fn accent_soft() -> Rgba {
        accent().opacity(0.14)
    }

    pub fn accent_playhead() -> Rgba {
        accent().opacity(0.73)
    }

    pub fn accent_border() -> Rgba {
        accent().opacity(0.33)
    }

    pub fn green_soft() -> Rgba {
        green().opacity(0.10)
    }

    pub fn green_border() -> Rgba {
        green().opacity(0.27)
    }

    pub fn tint() -> Rgba {
        pick(0x9a9aa2, 0x52525b).opacity(0.10)
    }

    pub fn tint_hover() -> Rgba {
        pick(0x9a9aa2, 0x52525b).opacity(0.20)
    }

    pub fn transparent() -> Rgba {
        rgba(0x00000000)
    }

    pub fn scrim() -> Rgba {
        rgba(0x000000a6)
    }

    pub fn trim_handle() -> Rgba {
        rgba(0x00000044)
    }

    pub fn trim_handle_hover() -> Rgba {
        rgba(0xffffff66)
    }

    pub fn glass_soft() -> Rgba {
        pick(0xffffff, 0x000000).opacity(0.13)
    }

    pub fn glass_border() -> Rgba {
        pick(0xffffff, 0x000000).opacity(0.33)
    }

    /// Always-white foreground for accent/saturated fills, canvas overlays and badges.
    pub fn on_accent() -> Rgba {
        rgb(0xffffff)
    }

    /// Foreground for neutral gray fills (dark ink in dark mode, white in light).
    pub fn on_neutral() -> Rgba {
        pick(0x18181b, 0xffffff)
    }

    /// Deepest app background (timeline lanes, canvas letterbox void).
    pub fn bg() -> Rgba {
        pick(0x0b0b0d, 0xe8eaee)
    }
    /// Raised panel surfaces (cards, headers, side rails).
    pub fn panel() -> Rgba {
        pick(0x141417, 0xf5f6f8)
    }
    /// Controls / pills / wells.
    pub fn control() -> Rgba {
        pick(0x1c1c20, 0xffffff)
    }
    /// Hover / active highlight.
    pub fn hover() -> Rgba {
        pick(0x27272c, 0xe4e7ec)
    }
    /// Hairline borders.
    pub fn border() -> Rgba {
        pick(0x26262b, 0xd4d8df)
    }
    /// Primary text.
    pub fn text() -> Rgba {
        pick(0xe4e4e7, 0x18181b)
    }
    /// Secondary / header text (muted).
    pub fn dim() -> Rgba {
        pick(0x8e8e98, 0x52525b)
    }
    /// Dimmed tertiary text.
    pub fn dimmed() -> Rgba {
        pick(0x52525b, 0x8b8f98)
    }
    /// Pro Blue selection & primary action accent.
    pub fn accent() -> Rgba {
        let (dark, light) = accent_pair();
        pick(dark, light)
    }
    /// Selected timeline row & span subtle accent tint.
    pub fn span() -> Rgba {
        if is_light() {
            accent().opacity(0.12)
        } else {
            accent().opacity(0.18)
        }
    }
    /// Autosaved / success emerald.
    pub fn green() -> Rgba {
        pick(0x10b981, 0x059669)
    }
    /// Timecode readout accent.
    pub fn timecode() -> Rgba {
        pick(0x60a5fa, 0x2563eb)
    }
    /// Keyframe diamond amber.
    pub fn amber() -> Rgba {
        pick(0xf59e0b, 0xb45309)
    }
    /// Strong foreground (white in dark, near-black in light).
    pub fn white() -> Rgba {
        pick(0xffffff, 0x18181b)
    }
    /// Error / destructive red.
    pub fn danger() -> Rgba {
        pick(0xef4444, 0xdc2626)
    }
    /// Deepest background (below `bg`).
    pub fn void() -> Rgba {
        pick(0x09090b, 0xdfe2e7)
    }
    pub fn steel() -> Rgba {
        pick(0x71717a, 0x6b7280)
    }
    pub fn mist() -> Rgba {
        pick(0xd4d4d8, 0x3f3f46)
    }
    pub fn paper() -> Rgba {
        pick(0xfafafa, 0x18181b)
    }
    pub fn smoke() -> Rgba {
        pick(0x8f8f99, 0x6b7280)
    }
    pub fn haze() -> Rgba {
        pick(0x9a9aa2, 0x71717a)
    }
    pub fn fog() -> Rgba {
        pick(0xb5b5bd, 0x52525b)
    }
    pub fn pearl() -> Rgba {
        pick(0xc9c9cf, 0x3f3f46)
    }
    pub fn line2() -> Rgba {
        pick(0x26262c, 0xd4d8df)
    }
    pub fn silver() -> Rgba {
        pick(0xb2b2ba, 0x52525b)
    }
    pub fn onyx() -> Rgba {
        pick(0x111114, 0xf0f1f4)
    }
    pub fn graphite() -> Rgba {
        pick(0x131316, 0xeef0f3)
    }
    pub fn gunmetal() -> Rgba {
        pick(0x232326, 0xe2e5ea)
    }
    pub fn iron() -> Rgba {
        pick(0x1b1b1f, 0xf0f2f5)
    }
    pub fn ash() -> Rgba {
        pick(0xa3a3ab, 0x71717a)
    }
    pub fn crypt() -> Rgba {
        pick(0x0f0f12, 0xe4e6eb)
    }
    pub fn pewter() -> Rgba {
        pick(0x1f1f24, 0xf0f2f5)
    }
    pub fn dove() -> Rgba {
        pick(0x6e6e76, 0x6b7280)
    }
    pub fn c18181b() -> Rgba {
        pick(0x18181b, 0xf0f1f4)
    }
    pub fn c2b2b30() -> Rgba {
        pick(0x2b2b30, 0xdcdfe5)
    }
    pub fn c27272b() -> Rgba {
        pick(0x27272b, 0xe4e7ec)
    }
    pub fn c141416() -> Rgba {
        pick(0x141416, 0xf5f6f8)
    }
    pub fn c121214() -> Rgba {
        pick(0x121214, 0xf5f6f8)
    }
    pub fn c1a1a1e() -> Rgba {
        pick(0x1a1a1e, 0xf0f1f4)
    }
    pub fn c63636b() -> Rgba {
        pick(0x63636b, 0x71717a)
    }
    pub fn c0e0e11() -> Rgba {
        pick(0x0e0e11, 0xe8eaee)
    }
    pub fn c000000() -> Rgba {
        pick(0x000000, 0x000000)
    }
    pub fn c141414() -> Rgba {
        pick(0x141414, 0xf5f6f8)
    }
    pub fn c2e2e2e() -> Rgba {
        pick(0x2e2e2e, 0xd4d8df)
    }
    pub fn c262626() -> Rgba {
        pick(0x262626, 0xd4d8df)
    }
    pub fn c101013() -> Rgba {
        pick(0x101013, 0xe8eaee)
    }
    pub fn c323238() -> Rgba {
        pick(0x323238, 0xd0d4dc)
    }
    pub fn c2563eb() -> Rgba {
        pick(0x2563eb, 0x1d4ed8)
    }
    pub fn c16161a() -> Rgba {
        pick(0x16161a, 0xffffff)
    }
    pub fn c383840() -> Rgba {
        pick(0x383840, 0xb8bcc6)
    }
    pub fn cc4c4cc() -> Rgba {
        pick(0xc4c4cc, 0x3f3f46)
    }
    pub fn c36363c() -> Rgba {
        pick(0x36363c, 0xcfd3db)
    }

    // --- Modifier graph tokens ---
    pub fn graph_bg() -> Rgba {
        pick(0x101116, 0xeef0f3)
    }
    pub fn graph_panel() -> Rgba {
        pick(0x15161d, 0xf7f8fa)
    }
    pub fn graph_header() -> Rgba {
        pick(0x1a1b23, 0xf0f1f4)
    }
    pub fn graph_control() -> Rgba {
        pick(0x232430, 0xe4e7ec)
    }
    pub fn graph_border() -> Rgba {
        pick(0x2e303e, 0xd4d8df)
    }
    pub fn graph_border_strong() -> Rgba {
        pick(0x3a3c4e, 0xb8bcc6)
    }
    pub fn graph_selected_bg() -> Rgba {
        pick(0x1e2230, 0xdfe8fb)
    }
    pub fn graph_accent_text() -> Rgba {
        pick(0x93c5fd, 0x1d4ed8)
    }
    pub fn graph_muted() -> Rgba {
        pick(0x9ca3af, 0x52525b)
    }
    pub fn graph_dim() -> Rgba {
        pick(0x6b7280, 0x8b8f98)
    }
    pub fn graph_blue() -> Rgba {
        pick(0x38bdf8, 0x0284c7)
    }
    pub fn graph_blue_hover() -> Rgba {
        pick(0x0ea5e9, 0x0369a1)
    }
    pub fn graph_on_blue() -> Rgba {
        pick(0x0b1120, 0xffffff)
    }
    pub fn graph_green_active() -> Rgba {
        pick(0x15803d, 0x16a34a)
    }
    pub fn graph_green_hover() -> Rgba {
        pick(0x16a34a, 0x15803d)
    }
    pub fn graph_gold() -> Rgba {
        pick(0xfbbf24, 0xb45309)
    }
    pub fn graph_purple() -> Rgba {
        pick(0x8b5cf6, 0x7c3aed)
    }
    pub fn graph_danger_bg() -> Rgba {
        pick(0x2d1515, 0xfee2e2)
    }
    pub fn graph_danger_hover_bg() -> Rgba {
        pick(0x451a1a, 0xfecaca)
    }
    pub fn graph_danger_hover() -> Rgba {
        pick(0x7f1d1d, 0xfecaca)
    }
    pub fn graph_danger_hover_fg() -> Rgba {
        pick(0xfecaca, 0xb91c1c)
    }
    pub fn graph_danger_text() -> Rgba {
        pick(0xfca5a5, 0xb91c1c)
    }
    pub fn graph_warn_bg() -> Rgba {
        pick(0x28231a, 0xfef3c7)
    }
    pub fn graph_warn_text() -> Rgba {
        pick(0xfcd34d, 0x92400e)
    }
    pub fn graph_ok_bg() -> Rgba {
        pick(0x162c1e, 0xd1fae5)
    }
    pub fn graph_ok_text() -> Rgba {
        pick(0x6ee7b7, 0x047857)
    }
    pub fn graph_ok_value() -> Rgba {
        pick(0x34d399, 0x059669)
    }
    pub fn graph_red() -> Rgba {
        pick(0xef4444, 0xdc2626)
    }
    pub fn graph_red_soft() -> Rgba {
        pick(0xf87171, 0xdc2626)
    }

    // Node banner (bg, fg) pairs for each node family.
    pub fn banner_blue() -> (Rgba, Rgba) {
        (pick(0x1e3a8a, 0xdbeafe), pick(0x93c5fd, 0x1d4ed8))
    }
    pub fn banner_teal() -> (Rgba, Rgba) {
        (pick(0x0f766e, 0xccfbf1), pick(0x5eead4, 0x0f766e))
    }
    pub fn banner_purple() -> (Rgba, Rgba) {
        (pick(0x581c87, 0xf3e8ff), pick(0xd8b4fe, 0x7e22ce))
    }
    pub fn banner_green() -> (Rgba, Rgba) {
        (pick(0x14532d, 0xdcfce7), pick(0x86efac, 0x15803d))
    }
    pub fn banner_indigo() -> (Rgba, Rgba) {
        (pick(0x312e81, 0xe0e7ff), pick(0xc7d2fe, 0x4338ca))
    }
    pub fn banner_magenta() -> (Rgba, Rgba) {
        (pick(0x701a75, 0xfae8ff), pick(0xf0abfc, 0xa21caf))
    }
    pub fn banner_indigo_slate() -> (Rgba, Rgba) {
        (pick(0x312e81, 0xe0e7ff), pick(0xa5b4fc, 0x3730a3))
    }
    pub fn banner_spatial() -> (Rgba, Rgba) {
        (pick(0x134e4a, 0xccfbf1), pick(0x5eead4, 0x0f766e))
    }
    pub fn banner_amber() -> (Rgba, Rgba) {
        (pick(0x713f12, 0xfef9c3), pick(0xfde047, 0xa16207))
    }
    pub fn banner_driver() -> (Rgba, Rgba) {
        (pick(0x7f1d1d, 0xfee2e2), pick(0xfca5a5, 0xb91c1c))
    }
    pub fn banner_output() -> (Rgba, Rgba) {
        (pick(0x78350f, 0xfef3c7), pick(0xfde68a, 0x92400e))
    }

    // Socket value-type colours (used by graph wires, sockets and readouts).
    pub fn type_scalar() -> Rgba {
        pick(0x4ade80, 0x16a34a)
    }
    pub fn type_vec2() -> Rgba {
        pick(0x38bdf8, 0x0284c7)
    }
    pub fn type_vec3() -> Rgba {
        pick(0xa78bfa, 0x7c3aed)
    }
    pub fn type_color() -> Rgba {
        pick(0xfbbf24, 0xb45309)
    }
    pub fn type_dynamic() -> Rgba {
        pick(0x9ca3af, 0x6b7280)
    }

    pub fn u32_scalar() -> u32 {
        pick_u32(0x4ade80, 0x16a34a)
    }
    pub fn u32_vec2() -> u32 {
        pick_u32(0x38bdf8, 0x0284c7)
    }
    pub fn u32_color() -> u32 {
        pick_u32(0xfbbf24, 0xb45309)
    }
    pub fn u32_warn() -> u32 {
        pick_u32(0xf87171, 0xdc2626)
    }
    pub fn u32_blue() -> u32 {
        pick_u32(0x60a5fa, 0x2563eb)
    }
    pub fn u32_neutral() -> u32 {
        pick_u32(0xe5e7eb, 0x3f3f46)
    }
    pub fn u32_purple() -> u32 {
        pick_u32(0xc084fc, 0x7c3aed)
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
