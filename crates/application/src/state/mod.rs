use compositor::{AffineTransform2D, EvaluatedStack, LayerStackEvaluator, SceneGraph};
use gpui_kit::component::dock::DockArea;
use gpui_kit::component::input::InputState;
use gpui_kit::component::ThemeMode;
use gpui_kit::{Entity, Subscription, WeakEntity};
use project::{
    Asset, AutoTraceOptions, BlendMode, Color, Composition, Effect, EffectType, FillGradient,
    GradientType, Keyframe, KeyframeInterpolation, KeyframeTangent, Layer, LayerSource, Mask,
    MaskShapeKind, Path, PathPointKind, PlaybackClock, Project, Property, ShapeType, TimeCode,
    TraceRange, TrackMatteMode, Vec2, WarpPin,
};
use std::path::{Path as StdPath, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::modifier_graph_view::ModifierGraphView;

/// Active editing tool mimicking After Effects tools palette.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum EditorTool {
    #[default]
    Move, // 'V' Selection and translation
    Hand,          // 'H' Pan view
    Rotate,        // 'W' Rotation
    Pen,           // 'G' Vector pen / path drawing
    Text,          // 'T' Text layer placement
    ShapeRect,     // 'Q' Rectangle shape
    ShapeEllipse,  // 'Q' Ellipse shape
    ShapeTriangle, // 'Q' Triangle shape (Path layer)
    ShapePolygon,  // 'Q' Hexagon shape (Path layer)
    ShapeStar,     // 'Q' Star shape (Path layer)
}

impl EditorTool {
    /// Tools sharing one toolbar slot, in flyout order (Photoshop-style
    /// group: right-click the slot to pick a variant).
    pub const SHAPE_TOOLS: &'static [EditorTool] = &[
        Self::ShapeRect,
        Self::ShapeEllipse,
        Self::ShapeTriangle,
        Self::ShapePolygon,
        Self::ShapeStar,
    ];

    /// True for any shape-group variant (rectangle/ellipse/path shapes).
    pub const fn is_shape_tool(self) -> bool {
        matches!(
            self,
            Self::ShapeRect
                | Self::ShapeEllipse
                | Self::ShapeTriangle
                | Self::ShapePolygon
                | Self::ShapeStar
        )
    }

    /// Next variant in the shape group (wraps); non-shape tools return self.
    pub const fn group_next(self) -> Self {
        match self {
            Self::ShapeRect => Self::ShapeEllipse,
            Self::ShapeEllipse => Self::ShapeTriangle,
            Self::ShapeTriangle => Self::ShapePolygon,
            Self::ShapePolygon => Self::ShapeStar,
            Self::ShapeStar => Self::ShapeRect,
            _ => self,
        }
    }

    /// Toolbar icon for the tool.
    pub const fn icon(self) -> gpui_kit::assets::IconName {
        use gpui_kit::assets::IconName;
        match self {
            Self::Move => IconName::Move,
            Self::Hand => IconName::Hand,
            Self::Rotate => IconName::RotateCw,
            Self::Pen => IconName::Pen,
            Self::Text => IconName::Type,
            Self::ShapeRect => IconName::Square,
            Self::ShapeEllipse => IconName::Circle,
            Self::ShapeTriangle => IconName::Triangle,
            Self::ShapePolygon => IconName::Hexagon,
            Self::ShapeStar => IconName::Star,
        }
    }

    /// Human label for menus and tooltips.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Move => "Move",
            Self::Hand => "Hand",
            Self::Rotate => "Rotate",
            Self::Pen => "Pen",
            Self::Text => "Text",
            Self::ShapeRect => "Rectangle",
            Self::ShapeEllipse => "Ellipse",
            Self::ShapeTriangle => "Triangle",
            Self::ShapePolygon => "Polygon",
            Self::ShapeStar => "Star",
        }
    }
}

/// Query and cache all installed system fonts across Windows, macOS, and Linux.
pub fn available_system_fonts() -> &'static [String] {
    static FONTS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let mut set = std::collections::BTreeSet::new();
        for face in db.faces() {
            for (fam, _) in &face.families {
                if !fam.starts_with('@') && !fam.is_empty() {
                    set.insert(fam.clone());
                }
            }
        }
        if set.is_empty() {
            set.insert("Arial".to_string());
            set.insert("Helvetica".to_string());
            set.insert("Segoe UI".to_string());
            set.insert("Roboto".to_string());
            set.insert("Times New Roman".to_string());
            set.insert("Courier New".to_string());
            set.insert("Georgia".to_string());
        }
        set.into_iter().collect()
    })
}

/// Pick a sensible default font family for new text layers based on what is
/// actually installed on this machine (Windows, macOS, or Linux).
///
/// Never hardcodes a single family: prefers a list of common families when
/// present, otherwise falls back to the first enumerated system font, and
/// finally to the generic `sans-serif` alias.
pub fn default_font_family() -> String {
    let fonts = available_system_fonts();
    const PREFERRED: &[&str] = &[
        "Inter",
        "Segoe UI",
        "SF Pro Text",
        "Helvetica Neue",
        "Helvetica",
        "Arial",
        "Roboto",
        "Noto Sans",
        "DejaVu Sans",
        "Liberation Sans",
    ];
    for preferred in PREFERRED {
        if fonts.iter().any(|f| f.eq_ignore_ascii_case(preferred)) {
            return preferred.to_string();
        }
    }
    fonts
        .first()
        .cloned()
        .unwrap_or_else(|| "sans-serif".to_string())
}

/// Resolve a requested font family against installed system fonts in an
/// OS-agnostic way: returns the request unchanged when installed, otherwise
/// the machine-appropriate default from [`default_font_family`].
pub fn resolve_font_family(requested: &str) -> String {
    let trimmed = requested.trim();
    if trimmed.is_empty() {
        return default_font_family();
    }
    if available_system_fonts()
        .iter()
        .any(|f| f.eq_ignore_ascii_case(trimmed))
    {
        trimmed.to_string()
    } else {
        default_font_family()
    }
}

/// Pen path paint mode for newly drawn paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PathDrawMode {
    /// Fill plus outline (today's look).
    #[default]
    Both,
    /// Fill only (no stroke).
    Fill,
    /// Outline only (transparent fill).
    Stroke,
}

impl PathDrawMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Fill => "fill",
            Self::Stroke => "stroke",
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name {
            "fill" => Self::Fill,
            "stroke" => Self::Stroke,
            _ => Self::Both,
        }
    }
}

/// Viewport preview resolution. Full rasterizes at the capped box size (100% native quality);
/// Half renders at 1/2 resolution; Quarter at 1/4 resolution; Auto adapts during playback
/// on heavy compositions while maintaining full quality when paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewQuality {
    #[default]
    Full,
    Half,
    Quarter,
    Auto,
}

impl PreviewQuality {
    pub fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Half => "half",
            Self::Quarter => "quarter",
            Self::Auto => "auto",
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name {
            "full" => Self::Full,
            "half" => Self::Half,
            "quarter" => Self::Quarter,
            _ => Self::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Full => "Full",
            Self::Half => "Half",
            Self::Quarter => "Quarter",
            Self::Auto => "Auto",
        }
    }

    /// Resolution divisor for raster output sizes.
    pub const fn divisor(self) -> u32 {
        match self {
            Self::Full => 1,
            Self::Half => 2,
            Self::Quarter => 4,
            Self::Auto => 1,
        }
    }
}

/// Central application editor state managing the active project, playback clock,
/// layer selection, active tool, and composition evaluation.
pub struct EditorState {
    pub(crate) project: Arc<Project>,
    pub(crate) active_comp_id: String,
    pub(crate) clock: PlaybackClock,
    pub(crate) selected_layer_id: Option<String>,
    pub(crate) is_playing: bool,
    pub(crate) active_tool: EditorTool,
    /// Remembered shape-group variant (rectangle/ellipse/triangle/polygon/
    /// star): the grouped slot in both toolbars shows this when a non-shape
    /// tool is active. Synced by [`Self::set_tool`].
    pub(crate) last_shape_tool: EditorTool,
    /// Whether the shape-group flyout (right-click tool variants) is open.
    /// Shared by the top toolbar and the viewer tool strip.
    pub(crate) tool_flyout: bool,
    pub(crate) timeline_full_width: bool,
    /// Viewport snapping toggle (top toolbar magnet).
    pub(crate) snapping: bool,
    /// Scrub key currently open for After Effects-style keyboard entry.
    pub(crate) value_edit_key: Option<String>,
    /// Live single-line editor for `value_edit_key` (created on demand).
    pub(crate) value_editor: Option<Entity<InputState>>,
    pub(crate) value_editor_sub: Option<Subscription>,
    evaluator: LayerStackEvaluator,
    /// Toolbar tool defaults (edited in Properties > Tool Settings, used by
    /// new layers so tools behave consistently across the app).
    pub(crate) tool_font_size: f32,
    pub(crate) tool_text_color: Color,
    pub(crate) tool_shape_fill: Color,
    pub(crate) tool_solid_color: Color,
    /// Pen path paint mode + stroke width for newly drawn paths.
    pub(crate) tool_path_mode: PathDrawMode,
    pub(crate) tool_path_width: f32,
    /// Degrees per click for the Rotate tool.
    pub(crate) tool_rotate_step: f32,
    /// True while a drag/scrub gesture is active anywhere. The viewport
    /// rasterizer uses it to pick the cheap Shader Lab probe wash instead
    /// of the full per-pixel interpreter, so scrubbing stays fluid and
    /// full quality lands on release.
    pub(crate) preview_fast: bool,
    /// While true, `checkpoint()` is a no-op: gesture owners (color drags)
    /// take one undo step on press and suppress per-packet checkpoints.
    pub(crate) suppress_checkpoint: bool,
    /// Sticky preview resolution (View menu). Combined with `preview_fast`
    /// (gestures/playback) to pick raster sizes.
    pub(crate) preview_quality: PreviewQuality,
    /// On-disk path of the open project, if it was saved/loaded.
    pub(crate) project_path: Option<PathBuf>,
    /// Session recent-file list for the File menu (newest first, cap 8).
    pub(crate) recent_projects: Vec<PathBuf>,
    /// Undo history (project snapshots with selection context).
    undo_stack: Vec<HistoryEntry>,
    /// Redo history, cleared by every new checkpoint.
    redo_stack: Vec<HistoryEntry>,
    /// True when Timeline Graph / Spline Editor view is toggled open.
    pub(crate) spline_editor_open: bool,
    /// Property path currently targeted in the Spline Editor (e.g. "transform.position.y").
    pub(crate) spline_prop_path: String,
    /// Mask node-edit target `(layer_id, mask_id)` for the viewport Path
    /// Editor. Pen clicks append to it while set (UI state, not undoable).
    pub(crate) active_mask_edit: Option<(String, String)>,
    /// Last timestamp 'M' was pressed in timeline for M / MM double-tap detection.
    pub(crate) last_m_press_time: Option<std::time::Instant>,
    /// True when MM shortcut expanded all mask properties.
    pub(crate) timeline_masks_reveal_all: bool,
    /// True when M shortcut toggled mask path visibility.
    pub(crate) timeline_masks_reveal_path: bool,
    /// Copied property link `(layer_id, prop_path)` for Copy Link / Paste Link.
    pub(crate) copied_property_link: Option<(String, String)>,
    /// Brief highlight toast when property link is copied or pasted.
    pub(crate) property_link_toast: Option<String>,
    /// Copied layer snapshot for Copy / Paste Layer (context menus).
    pub(crate) layer_clipboard: Option<Layer>,
    /// Copied asset id for Copy / Paste Asset (project panel menus).
    pub(crate) asset_clipboard: Option<String>,
    /// User-saved animation presets (captured from a layer's keyframes and
    /// persisted to disk so they survive restarts).
    pub(crate) user_animation_presets: Vec<UserAnimationPreset>,
    /// Effect packages installed in the app config folder.
    pub(crate) installed_effects: Vec<project::plugin::InstalledEffect>,
    /// Registered OpenFX bundles (metadata only; this host has no runtime).
    pub(crate) ofx_bundles: Vec<project::plugin::OfxBundle>,
    /// Bumped on install/enable/remove/scan so panels repaint.
    pub(crate) plugins_rev: u64,
    /// Workspace dock and the single retargetable node-graph panel, both weak:
    /// the view tree owns them and the editor only borrows. Set by `AppView`.
    dock_area: Option<WeakEntity<DockArea>>,
    graph_view: Option<WeakEntity<ModifierGraphView>>,
}

impl EditorState {
    /// Mutable project access; clone-on-write keeps undo snapshots intact.
    pub fn project_mut(&mut self) -> &mut Project {
        Arc::make_mut(&mut self.project)
    }

    pub fn dock_area(&self) -> Option<WeakEntity<DockArea>> {
        self.dock_area.clone()
    }

    pub fn set_dock_area(&mut self, dock: &Entity<DockArea>) {
        self.dock_area = Some(dock.downgrade());
    }

    pub fn graph_view(&self) -> Option<WeakEntity<ModifierGraphView>> {
        self.graph_view.clone()
    }

    pub fn set_graph_view(&mut self, view: &Entity<ModifierGraphView>) {
        self.graph_view = Some(view.downgrade());
    }
}

/// One animatable track captured inside a [`UserAnimationPreset`]. The
/// `path` mirrors the canonical property paths used elsewhere
/// (`transform.position`, `transform.scale`, `transform.rotation`,
/// `transform.anchor_point`, `opacity`) so a preset can be applied to any
/// layer by matching paths.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum PresetTrack {
    Vec2 {
        path: String,
        keyframes: Vec<Keyframe<Vec2>>,
    },
    F32 {
        path: String,
        keyframes: Vec<Keyframe<f32>>,
    },
}

/// A named set of keyframed properties captured from a layer, re-appliable
/// to any other layer. Serialized to JSON on disk.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct UserAnimationPreset {
    pub name: String,
    pub tracks: Vec<PresetTrack>,
}

impl UserAnimationPreset {
    /// Capture every animated transform/opacity track on `layer`. Tracks are
    /// omitted when the property carries no keyframes, so an unanimated layer
    /// yields an empty preset (the caller reports that as an error).
    pub fn capture(layer: &Layer, name: impl Into<String>) -> Self {
        let mut tracks = Vec::new();
        let t = &layer.transform;
        if t.anchor_point.is_animated() {
            tracks.push(PresetTrack::Vec2 {
                path: "transform.anchor_point".to_string(),
                keyframes: t.anchor_point.keyframes.clone(),
            });
        }
        if t.position.is_animated() {
            tracks.push(PresetTrack::Vec2 {
                path: "transform.position".to_string(),
                keyframes: t.position.keyframes.clone(),
            });
        }
        if t.scale.is_animated() {
            tracks.push(PresetTrack::Vec2 {
                path: "transform.scale".to_string(),
                keyframes: t.scale.keyframes.clone(),
            });
        }
        if t.rotation.is_animated() {
            tracks.push(PresetTrack::F32 {
                path: "transform.rotation".to_string(),
                keyframes: t.rotation.keyframes.clone(),
            });
        }
        for (path, prop) in [
            ("transform.position_z", &t.position_z),
            ("transform.anchor_z", &t.anchor_z),
            ("transform.rotation_x", &t.rotation_x),
            ("transform.rotation_y", &t.rotation_y),
        ] {
            if prop.is_animated() {
                tracks.push(PresetTrack::F32 {
                    path: path.to_string(),
                    keyframes: prop.keyframes.clone(),
                });
            }
        }
        if layer.opacity.is_animated() {
            tracks.push(PresetTrack::F32 {
                path: "opacity".to_string(),
                keyframes: layer.opacity.keyframes.clone(),
            });
        }
        Self {
            name: name.into(),
            tracks,
        }
    }
}

/// On-disk location for the persisted user-preset list
/// (`<config>/MotionStudio/animation_presets.json`).
fn user_presets_file() -> Option<PathBuf> {
    app_config_dir().map(|d| d.join("animation_presets.json"))
}

/// App-owned writable config directory (`<config>/MotionStudio`).
fn app_config_dir() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("MotionStudio"))
}

/// Installed effect packages live here (`<config>/MotionStudio/effects`).
fn effects_dir() -> Option<PathBuf> {
    app_config_dir().map(|d| d.join("effects"))
}

/// Plug-in state file (disabled effects + registered OFX bundles).
fn plugin_registry_file() -> Option<PathBuf> {
    app_config_dir().map(|d| d.join("plugins.json"))
}

/// Load installed effects + OFX bundles, tolerating missing files.
fn load_plugin_state() -> (
    Vec<project::plugin::InstalledEffect>,
    Vec<project::plugin::OfxBundle>,
) {
    let Some(config) = app_config_dir() else {
        return (Vec::new(), Vec::new());
    };
    let registry = project::plugin::load_registry(&config.join("plugins.json"));
    let effects = project::plugin::load_installed_effects(&config.join("effects"), &registry);
    (effects, registry.ofx_bundles)
}

/// Accent palette names offered in Settings; index picks the accent pair
/// used by `panels::ae::accent` (index 0 is the classic Pro Blue).
pub const ACCENT_NAMES: &[&str] = &[
    "blue", "violet", "emerald", "orange", "red", "cyan", "pink", "amber", "teal", "indigo",
    "rose", "lime", "sky", "fuchsia", "slate",
];

static ACCENT_INDEX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Index of the active accent in `ACCENT_NAMES`.
pub fn accent_index() -> usize {
    ACCENT_INDEX.load(std::sync::atomic::Ordering::Relaxed)
}

/// Select the active accent (clamped to `ACCENT_NAMES`).
pub fn set_accent_index(index: usize) {
    ACCENT_INDEX.store(
        index.min(ACCENT_NAMES.len() - 1),
        std::sync::atomic::Ordering::Relaxed,
    );
}

fn accent_index_from_name(name: Option<&str>) -> usize {
    name.and_then(|n| ACCENT_NAMES.iter().position(|a| a.eq_ignore_ascii_case(n)))
        .unwrap_or(0)
}

/// Parse the theme mode from the settings shape (`light`/`dark`).
fn theme_mode_from_string(s: Option<&str>) -> Option<ThemeMode> {
    match s {
        Some("light") => Some(ThemeMode::Light),
        Some("dark") => Some(ThemeMode::Dark),
        _ => None,
    }
}

/// Complete user settings persisted in `<config>/MotionStudio/settings.json`.
/// Every field defaults so partial files from older versions still load.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: String,
    pub accent: String,
    pub preview_quality: String,
    pub snapping: bool,
    pub timeline_full_width: bool,
    pub overlays_enabled: bool,
    pub graph_show_grid: bool,
    pub tool_font_size: f32,
    pub tool_rotate_step: f32,
    pub tool_path_width: f32,
    pub tool_path_mode: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            accent: "blue".to_string(),
            preview_quality: "auto".to_string(),
            snapping: true,
            timeline_full_width: false,
            overlays_enabled: true,
            graph_show_grid: true,
            tool_font_size: 48.0,
            tool_rotate_step: 15.0,
            tool_path_width: 2.0,
            tool_path_mode: "both".to_string(),
        }
    }
}

impl AppSettings {
    pub fn theme_mode(&self) -> ThemeMode {
        theme_mode_from_string(Some(&self.theme)).unwrap_or(ThemeMode::Dark)
    }

    pub fn accent_idx(&self) -> usize {
        accent_index_from_name(Some(&self.accent))
    }

    pub fn quality(&self) -> PreviewQuality {
        PreviewQuality::from_name(&self.preview_quality)
    }

    pub fn path_mode(&self) -> PathDrawMode {
        PathDrawMode::from_name(&self.tool_path_mode)
    }
}

/// Read settings from an explicit path (missing/corrupt -> defaults).
pub(crate) fn load_settings_from(path: &StdPath) -> AppSettings {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<AppSettings>(&text).ok())
        .unwrap_or_default()
}

/// Read settings from the real config path (defaults when unavailable).
pub fn load_settings() -> AppSettings {
    app_config_dir()
        .map(|d| load_settings_from(&d.join("settings.json")))
        .unwrap_or_default()
}

/// Persist settings to an explicit path (creates parent dirs).
pub(crate) fn store_settings_to(path: &StdPath, settings: &AppSettings) -> Result<(), String> {
    let text =
        serde_json::to_string_pretty(settings).map_err(|e| format!("serialize failed: {e}"))?;
    write_file_atomic(path, &text)
}

/// Write text to path atomically: sibling temp file, then rename over
/// the destination, so a crash mid-write never truncates the old file.
pub(crate) fn write_file_atomic(path: &StdPath, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
        }
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, text).map_err(|e| format!("write failed: {e}"))?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("rename failed: {e}"));
    }
    Ok(())
}

/// Persist settings to the real config path (best-effort: a failed config
/// write must not block live theme/settings changes).
pub fn store_settings(settings: &AppSettings) {
    if let Some(dir) = app_config_dir() {
        let _ = store_settings_to(&dir.join("settings.json"), settings);
    }
}

/// Read the persisted app theme from `path` (missing/corrupt -> Dark default).
#[allow(dead_code)] // exercised by tests and config tooling
pub(crate) fn load_stored_theme_from(path: &StdPath) -> ThemeMode {
    load_settings_from(path).theme_mode()
}

/// Read the persisted app theme, defaulting Dark.
pub fn load_stored_theme() -> ThemeMode {
    load_settings().theme_mode()
}

/// Persist the app theme to `path`, preserving the other saved settings.
pub(crate) fn store_theme_to(path: &StdPath, mode: ThemeMode) -> Result<(), String> {
    let mut settings = load_settings_from(path);
    settings.theme = mode.name().to_string();
    store_settings_to(path, &settings)
}

/// Persist the app theme to the real settings path (best-effort).
pub fn store_theme(mode: ThemeMode) {
    if let Some(dir) = app_config_dir() {
        let _ = store_theme_to(&dir.join("settings.json"), mode);
    }
}

/// Read persisted user presets, tolerating a missing or corrupt file.
fn load_user_animation_presets() -> Vec<UserAnimationPreset> {
    match user_presets_file() {
        Some(path) => load_presets_from(&path),
        None => Vec::new(),
    }
}

/// Parse a preset list from an explicit path (missing/corrupt → empty).
pub(crate) fn load_presets_from(path: &StdPath) -> Vec<UserAnimationPreset> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// Write the user-preset list to the config dir.
fn save_user_animation_presets(list: &[UserAnimationPreset]) -> Result<(), String> {
    let path = user_presets_file().ok_or_else(|| "no config directory available".to_string())?;
    save_presets_to(&path, list)
}

/// Serialize a preset list to an explicit path, creating the directory.
pub(crate) fn save_presets_to(path: &StdPath, list: &[UserAnimationPreset]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(list).map_err(|e| format!("serialize failed: {e}"))?;
    write_file_atomic(path, &text)
}

/// One undo/redo snapshot: the whole project plus UI context.
/// Projects are small (layers + effects), so full snapshots stay cheap
/// and every mutation path shares one mechanism — predictable and easy
/// to extend (new mutating methods just call `checkpoint()` first).
#[derive(Debug, Clone)]
struct HistoryEntry {
    project: Arc<Project>,
    active_comp_id: String,
    selected_layer_id: Option<String>,
}

impl HistoryEntry {
    fn capture(s: &EditorState) -> Self {
        Self {
            project: s.project.clone(),
            active_comp_id: s.active_comp_id.clone(),
            selected_layer_id: s.selected_layer_id.clone(),
        }
    }

    fn restore(&self, s: &mut EditorState) {
        s.project = self.project.clone();
        s.active_comp_id = self.active_comp_id.clone();
        s.selected_layer_id = self.selected_layer_id.clone();
    }
}

/// Easing presets for the Graph / Spline Editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EasingPreset {
    Linear,
    Hold,
    SineIn,
    SineOut,
    SineInOut,
    QuadIn,
    QuadOut,
    QuadInOut,
    CubicIn,
    CubicOut,
    CubicInOut,
    QuartIn,
    QuartOut,
    QuartInOut,
    QuintIn,
    QuintOut,
    QuintInOut,
    ExpoIn,
    ExpoOut,
    ExpoInOut,
    CircIn,
    CircOut,
    CircInOut,
    BackIn,
    BackOut,
    BackInOut,
    EasyEase,
    AppleDecel,
    Punchy,
}

impl EasingPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Hold => "Hold",
            Self::SineIn => "Sine In",
            Self::SineOut => "Sine Out",
            Self::SineInOut => "Sine In Out",
            Self::QuadIn => "Quad In",
            Self::QuadOut => "Quad Out",
            Self::QuadInOut => "Quad In Out",
            Self::CubicIn => "Cubic In",
            Self::CubicOut => "Cubic Out",
            Self::CubicInOut => "Cubic In Out",
            Self::QuartIn => "Quart In",
            Self::QuartOut => "Quart Out",
            Self::QuartInOut => "Quart In Out",
            Self::QuintIn => "Quint In",
            Self::QuintOut => "Quint Out",
            Self::QuintInOut => "Quint In Out",
            Self::ExpoIn => "Expo In",
            Self::ExpoOut => "Expo Out",
            Self::ExpoInOut => "Expo In Out",
            Self::CircIn => "Circ In",
            Self::CircOut => "Circ Out",
            Self::CircInOut => "Circ In Out",
            Self::BackIn => "Back In",
            Self::BackOut => "Back Out",
            Self::BackInOut => "Back In Out",
            Self::EasyEase => "Easy Ease",
            Self::AppleDecel => "Apple Decel",
            Self::Punchy => "Punchy",
        }
    }
}

fn apply_easing_to_prop<T: project::Interpolate>(
    prop: &mut project::Property<T>,
    easing: EasingPreset,
) {
    for kf in prop.keyframes_mut() {
        match easing {
            EasingPreset::Linear => {
                kf.interpolation = project::KeyframeInterpolation::Linear;
                kf.out_tangent = Some(project::KeyframeTangent::new(1.0 / 3.0, 1.0 / 3.0));
                kf.in_tangent = Some(project::KeyframeTangent::new(2.0 / 3.0, 2.0 / 3.0));
            }
            EasingPreset::Hold => {
                kf.interpolation = project::KeyframeInterpolation::Hold;
                kf.in_tangent = None;
                kf.out_tangent = None;
            }
            _ => {
                kf.interpolation = project::KeyframeInterpolation::Bezier;
                let (out_p, in_p) = match easing {
                    EasingPreset::SineIn => ((0.47, 0.0), (0.745, 0.715)),
                    EasingPreset::SineOut => ((0.39, 0.575), (0.565, 1.0)),
                    EasingPreset::SineInOut => ((0.445, 0.05), (0.55, 0.95)),
                    EasingPreset::QuadIn => ((0.55, 0.085), (0.68, 0.53)),
                    EasingPreset::QuadOut => ((0.25, 0.46), (0.45, 0.94)),
                    EasingPreset::QuadInOut => ((0.455, 0.03), (0.515, 0.955)),
                    EasingPreset::CubicIn => ((0.55, 0.055), (0.675, 0.19)),
                    EasingPreset::CubicOut => ((0.215, 0.61), (0.355, 1.0)),
                    EasingPreset::CubicInOut => ((0.645, 0.045), (0.355, 1.0)),
                    EasingPreset::QuartIn => ((0.895, 0.03), (0.685, 0.22)),
                    EasingPreset::QuartOut => ((0.165, 0.84), (0.44, 1.0)),
                    EasingPreset::QuartInOut => ((0.77, 0.0), (0.175, 1.0)),
                    EasingPreset::QuintIn => ((0.755, 0.05), (0.855, 0.06)),
                    EasingPreset::QuintOut => ((0.23, 1.0), (0.32, 0.0)),
                    EasingPreset::QuintInOut => ((0.86, 0.0), (0.07, 1.0)),
                    EasingPreset::ExpoIn => ((0.95, 0.05), (0.795, 0.035)),
                    EasingPreset::ExpoOut => ((0.19, 1.0), (0.22, 1.0)),
                    EasingPreset::ExpoInOut => ((1.0, 0.0), (0.0, 1.0)),
                    EasingPreset::CircIn => ((0.6, 0.04), (0.98, 0.335)),
                    EasingPreset::CircOut => ((0.075, 0.82), (0.165, 1.0)),
                    EasingPreset::CircInOut => ((0.785, 0.135), (0.15, 0.86)),
                    EasingPreset::BackIn => ((0.6, -0.28), (0.735, 0.045)),
                    EasingPreset::BackOut => ((0.175, 0.885), (0.32, 1.275)),
                    EasingPreset::BackInOut => ((0.68, -0.55), (0.265, 1.55)),
                    EasingPreset::EasyEase => ((0.42, 0.0), (0.58, 1.0)),
                    EasingPreset::AppleDecel => ((0.0, 0.0), (0.2, 1.0)),
                    EasingPreset::Punchy => ((0.8, 0.0), (0.2, 1.0)),
                    _ => ((0.0, 0.0), (1.0, 1.0)), // Unreachable
                };
                kf.out_tangent = Some(project::KeyframeTangent::new(out_p.0, out_p.1));
                kf.in_tangent = Some(project::KeyframeTangent::new(in_p.0, in_p.1));
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationPreset {
    FadeIn,
    SlideInUp,
    SlideInDown,
    SlideInLeft,
    SlideInRight,
    PopIn,
    DropIn,
    WhipIn,
    FadeOut,
    SlideOutUp,
    SlideOutDown,
    SlideOutLeft,
    SlideOutRight,
    ShrinkOut,
    DropOut,
    Pulse,
    Shake,
    Float,
    Spin,
    Flash,
}

impl AnimationPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::FadeIn => "Fade In",
            Self::SlideInUp => "Slide In Up",
            Self::SlideInDown => "Slide In Down",
            Self::SlideInLeft => "Slide In Left",
            Self::SlideInRight => "Slide In Right",
            Self::PopIn => "Pop In",
            Self::DropIn => "Drop In",
            Self::WhipIn => "Whip In",
            Self::FadeOut => "Fade Out",
            Self::SlideOutUp => "Slide Out Up",
            Self::SlideOutDown => "Slide Out Down",
            Self::SlideOutLeft => "Slide Out Left",
            Self::SlideOutRight => "Slide Out Right",
            Self::ShrinkOut => "Shrink Out",
            Self::DropOut => "Drop Out",
            Self::Pulse => "Pulse",
            Self::Shake => "Shake",
            Self::Float => "Float",
            Self::Spin => "Spin",
            Self::Flash => "Flash",
        }
    }
}

// --- Spline / graph editor data + mutations ---
//
// Graph paths name scalar animated values: `transform.anchor_point.x`,
// `transform.position.y`, `transform.scale.x`, `transform.rotation`,
// `opacity`, `text.font_size`, `shape.rect_width`, ...,
// `effect:<effect_id>:<param>`. The Graph panel owns drawing; these
// methods own enumeration, sampling, and keyframe edits.

/// One keyframe point for the graph editor.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphKey {
    pub t: f64,
    pub v: f32,
    pub interp: KeyframeInterpolation,
    pub in_tan: Option<(f32, f32)>,
    pub out_tan: Option<(f32, f32)>,
}

/// One plottable series (a scalar prop with keyframes).
#[derive(Debug, Clone)]
pub struct GraphSeries {
    pub path: String,
    pub label: String,
    pub color: (f32, f32, f32),
    pub keys: Vec<GraphKey>,
}

/// True for the whole 2D transform paths themselves (`transform.position`),
/// as opposed to their per-axis forms.
fn is_whole_transform_path(prop_path: &str) -> bool {
    matches!(
        prop_path,
        "transform.anchor_point" | "transform.position" | "transform.scale"
    )
}

/// Whole-value transform path behind a per-axis path, if any.
fn whole_transform_path(prop_path: &str) -> Option<&'static str> {
    match prop_path {
        "transform.anchor_point.x" | "transform.anchor_point.y" => Some("transform.anchor_point"),
        "transform.position.x" | "transform.position.y" => Some("transform.position"),
        "transform.scale.x" | "transform.scale.y" => Some("transform.scale"),
        _ => None,
    }
}

/// Resolve a graph path to a mutable scalar (`f32`) property on a layer.
///
/// Vec2-backed paths (`transform.position.x`, ...) return `None` here:
/// Vec2 components are edited through the dedicated Vec2 arms in
/// `move_graph_keyframe` / `cycle_graph_key_interp` /
/// `set_graph_key_tangents`, never through this scalar helper.
fn graph_prop_mut<'a>(layer: &'a mut Layer, path: &str) -> Option<&'a mut Property<f32>> {
    let (base, comp) = match path.rsplit_once('.') {
        Some((b, c)) if ["x", "y"].contains(&c) => (b, Some(c)),
        _ => (path, None),
    };
    let _ = comp;
    match base {
        // Vec2-backed bases have no scalar property; see doc comment above.
        "transform.anchor_point" | "transform.position" | "transform.scale" => None,
        "transform.rotation" => Some(&mut layer.transform.rotation),
        "transform.position_z" => Some(&mut layer.transform.position_z),
        "transform.anchor_z" => Some(&mut layer.transform.anchor_z),
        "transform.rotation_x" => Some(&mut layer.transform.rotation_x),
        "transform.rotation_y" => Some(&mut layer.transform.rotation_y),
        "opacity" => Some(&mut layer.opacity),
        "text.font_size" => match &mut layer.source {
            LayerSource::Text { font_size, .. } => Some(font_size),
            _ => None,
        },
        "text.tracking" => match &mut layer.source {
            LayerSource::Text { tracking, .. } => Some(tracking),
            _ => None,
        },
        "text.leading" => match &mut layer.source {
            LayerSource::Text { leading, .. } => Some(leading),
            _ => None,
        },
        "text.stroke_width" => match &mut layer.source {
            LayerSource::Text { stroke_width, .. } => Some(stroke_width),
            _ => None,
        },
        "text.baseline_shift" => match &mut layer.source {
            LayerSource::Text { baseline_shift, .. } => Some(baseline_shift),
            _ => None,
        },
        "text.box_width" => match &mut layer.source {
            LayerSource::Text { box_width, .. } => Some(box_width),
            _ => None,
        },
        "shape.rect_width" => match &mut layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Rectangle { width, .. },
            } => Some(width),
            _ => None,
        },
        "shape.rect_height" => match &mut layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Rectangle { height, .. },
            } => Some(height),
            _ => None,
        },
        "shape.corner_radius" => match &mut layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Rectangle { corner_radius, .. },
            } => Some(corner_radius),
            _ => None,
        },
        "shape.ellipse_rx" => match &mut layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Ellipse { radius_x, .. },
            } => Some(radius_x),
            _ => None,
        },
        "shape.ellipse_ry" => match &mut layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Ellipse { radius_y, .. },
            } => Some(radius_y),
            _ => None,
        },
        _ => {
            let rest = base.strip_prefix("effect:")?;
            let (eid, pname) = rest.split_once(':')?;

            let fx = layer.get_effect_mut(eid)?;
            Some(fx.get_param_property_mut(pname)?)
        }
    }
}

/// Split a graph path into its base and optional Vec2 component.
/// Returns `None` for malformed paths. Scalar paths (rotation,
/// opacity, effect params, ...) carry no component.
fn split_graph_path(path: &str) -> Option<(&str, Option<usize>)> {
    if let Some((b, c)) = path.rsplit_once('.') {
        if c == "x" {
            return Some((b, Some(0)));
        }
        if c == "y" {
            return Some((b, Some(1)));
        }
    }
    // No component suffix: valid for scalar bases, resolved per base.
    Some((path, None))
}

/// Read-only snapshot of one scalar graph property.
fn graph_prop_read(layer: &Layer, path: &str) -> Option<(Vec<GraphKey>, f32)> {
    let (base, comp) = split_graph_path(path)?;
    // Vec2 bases require an explicit component; scalar bases must not
    // have one.
    let is_vec2_base = matches!(
        base,
        "transform.anchor_point" | "transform.position" | "transform.scale"
    );
    if is_vec2_base && comp.is_none() {
        return None;
    }
    if !is_vec2_base && comp.is_some() {
        return None;
    }
    let axis = comp.unwrap_or(1);
    let take_f32 = |prop: &Property<f32>| -> (Vec<GraphKey>, f32) {
        let keys = prop
            .keyframes()
            .iter()
            .map(|k| GraphKey {
                t: k.time_seconds(),
                v: k.value,
                interp: k.interpolation,
                in_tan: k.in_tangent.map(|t| (t.x, t.y)),
                out_tan: k.out_tangent.map(|t| (t.x, t.y)),
            })
            .collect();
        (keys, prop.value)
    };
    let take_vec2 = |prop: &Property<Vec2>| -> (Vec<GraphKey>, f32) {
        let keys = prop
            .keyframes()
            .iter()
            .map(|k| GraphKey {
                t: k.time_seconds(),
                v: if axis == 0 { k.value.x } else { k.value.y },
                interp: k.interpolation,
                in_tan: k.in_tangent.map(|t| (t.x, t.y)),
                out_tan: k.out_tangent.map(|t| (t.x, t.y)),
            })
            .collect();
        let cur = if axis == 0 {
            prop.value.x
        } else {
            prop.value.y
        };
        (keys, cur)
    };
    Some(match base {
        "transform.anchor_point" => take_vec2(&layer.transform.anchor_point),
        "transform.position" => take_vec2(&layer.transform.position),
        "transform.scale" => take_vec2(&layer.transform.scale),
        "transform.rotation" => take_f32(&layer.transform.rotation),
        "transform.position_z" => take_f32(&layer.transform.position_z),
        "transform.anchor_z" => take_f32(&layer.transform.anchor_z),
        "transform.rotation_x" => take_f32(&layer.transform.rotation_x),
        "transform.rotation_y" => take_f32(&layer.transform.rotation_y),
        "opacity" => take_f32(&layer.opacity),
        "text.font_size" => match &layer.source {
            LayerSource::Text { font_size, .. } => take_f32(font_size),
            _ => return None,
        },
        "text.tracking" => match &layer.source {
            LayerSource::Text { tracking, .. } => take_f32(tracking),
            _ => return None,
        },
        "text.leading" => match &layer.source {
            LayerSource::Text { leading, .. } => take_f32(leading),
            _ => return None,
        },
        "text.stroke_width" => match &layer.source {
            LayerSource::Text { stroke_width, .. } => take_f32(stroke_width),
            _ => return None,
        },
        "text.baseline_shift" => match &layer.source {
            LayerSource::Text { baseline_shift, .. } => take_f32(baseline_shift),
            _ => return None,
        },
        "text.box_width" => match &layer.source {
            LayerSource::Text { box_width, .. } => take_f32(box_width),
            _ => return None,
        },
        "shape.rect_width" => match &layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Rectangle { width, .. },
            } => take_f32(width),
            _ => return None,
        },
        "shape.rect_height" => match &layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Rectangle { height, .. },
            } => take_f32(height),
            _ => return None,
        },
        "shape.corner_radius" => match &layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Rectangle { corner_radius, .. },
            } => take_f32(corner_radius),
            _ => return None,
        },
        "shape.ellipse_rx" => match &layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Ellipse { radius_x, .. },
            } => take_f32(radius_x),
            _ => return None,
        },
        "shape.ellipse_ry" => match &layer.source {
            LayerSource::Shape {
                shape_type: ShapeType::Ellipse { radius_y, .. },
            } => take_f32(radius_y),
            _ => return None,
        },
        _ => {
            let rest = base.strip_prefix("effect:")?;
            let mut parts = rest.splitn(2, ':');
            let (eid, pname) = (parts.next()?, parts.next()?);
            take_f32(layer.get_effect(eid)?.get_param_property(pname)?)
        }
    })
}

/// Candidate graph paths for a layer (labels + palette).
fn graph_candidates(layer: &Layer) -> Vec<(String, String)> {
    let mut out = vec![
        (
            "transform.anchor_point.x".to_string(),
            "Anchor X".to_string(),
        ),
        (
            "transform.anchor_point.y".to_string(),
            "Anchor Y".to_string(),
        ),
        ("transform.position.x".to_string(), "Position X".to_string()),
        ("transform.position.y".to_string(), "Position Y".to_string()),
        ("transform.scale.x".to_string(), "Scale X".to_string()),
        ("transform.scale.y".to_string(), "Scale Y".to_string()),
        ("transform.rotation".to_string(), "Rotation".to_string()),
        ("transform.position_z".to_string(), "Position Z".to_string()),
        ("transform.anchor_z".to_string(), "Anchor Z".to_string()),
        ("transform.rotation_x".to_string(), "Rotation X".to_string()),
        ("transform.rotation_y".to_string(), "Rotation Y".to_string()),
        ("opacity".to_string(), "Opacity".to_string()),
    ];
    match &layer.source {
        LayerSource::Text { .. } => {
            out.push(("text.font_size".to_string(), "Font Size".to_string()));
            out.push(("text.tracking".to_string(), "Tracking".to_string()));
            out.push(("text.leading".to_string(), "Leading".to_string()));
            out.push(("text.stroke_width".to_string(), "Stroke Width".to_string()));
            out.push((
                "text.baseline_shift".to_string(),
                "Baseline Shift".to_string(),
            ));
            out.push(("text.box_width".to_string(), "Box Width".to_string()));
        }
        LayerSource::Shape { shape_type } => match shape_type {
            ShapeType::Rectangle { .. } => {
                out.push(("shape.rect_width".to_string(), "Rect Width".to_string()));
                out.push(("shape.rect_height".to_string(), "Rect Height".to_string()));
                out.push((
                    "shape.corner_radius".to_string(),
                    "Corner Radius".to_string(),
                ));
            }
            ShapeType::Ellipse { .. } => {
                out.push(("shape.ellipse_rx".to_string(), "Ellipse RX".to_string()));
                out.push(("shape.ellipse_ry".to_string(), "Ellipse RY".to_string()));
            }
            _ => {}
        },
        _ => {}
    }
    for eff in &layer.effects {
        // Every scalar the Properties panel and timeline can animate, from
        // the same widget declarations both views enumerate — new effect
        // params appear here with no per-effect list to keep in sync.
        // (Color/bool params stay timeline-only: the graph plots f32 curves.)
        for decl in eff.declarations() {
            if !decl.is_scalar() {
                continue;
            }
            if eff.get_param_property(&decl.field).is_none() {
                continue;
            }
            out.push((
                format!("effect:{}:{}", eff.id, decl.field),
                format!("{} · {}", eff.name, decl.label),
            ));
        }
    }
    out
}

const GRAPH_COLORS: [(f32, f32, f32); 8] = [
    (0.95, 0.45, 0.45),
    (0.45, 0.75, 0.95),
    (0.55, 0.85, 0.45),
    (0.95, 0.8, 0.35),
    (0.75, 0.55, 0.95),
    (0.95, 0.6, 0.8),
    (0.5, 0.9, 0.85),
    (0.9, 0.9, 0.9),
];

/// Unique `mask_N` id within a layer.
fn next_mask_id(layer: &Layer) -> String {
    let mut counter = layer.masks.len() + 1;
    let mut id = format!("mask_{counter}");
    while layer.get_mask(&id).is_some() {
        counter += 1;
        id = format!("mask_{counter}");
    }
    id
}

/// All plottable (animated) series for a layer.
fn with_graph_scalar<R>(
    layer: &mut Layer,
    path: &str,
    f: impl FnOnce(&mut Property<f32>) -> R,
) -> Option<R> {
    graph_prop_mut(layer, path).map(f)
}

/// Compact per-key easing for the spline bottom bar (AE key interp row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEase {
    Linear,
    EaseIn,
    EaseOut,
    Hold,
}

impl KeyEase {
    /// Slug for stable test ids (`graph_ease_{slug}_…`).
    pub const fn slug(self) -> &'static str {
        match self {
            KeyEase::Linear => "linear",
            KeyEase::EaseIn => "ease_in",
            KeyEase::EaseOut => "ease_out",
            KeyEase::Hold => "hold",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            KeyEase::Linear => "Linear",
            KeyEase::EaseIn => "Ease In",
            KeyEase::EaseOut => "Ease Out",
            KeyEase::Hold => "Hold",
        }
    }
}

/// Find the keyframe nearest `at_s` (within `tol`) for mutation.
fn find_keyframe_mut<T>(
    kfs: &mut [project::Keyframe<T>],
    at_s: f64,
    tol: f64,
) -> Option<&mut project::Keyframe<T>> {
    kfs.iter_mut()
        .find(|k| (k.time_seconds() - at_s).abs() <= tol)
}

/// Route a graph path to its keyframe track and run `edit` on the key
/// nearest `at_s`. One routing table for the cycle/set paths (same
/// coverage as the old `cycle_graph_key_interp` match).
fn edit_graph_keyframe(
    layer: &mut Layer,
    path: &str,
    at_s: f64,
    tol: f64,
    mut edit: impl FnMut(
        &mut KeyframeInterpolation,
        &mut Option<KeyframeTangent>,
        &mut Option<KeyframeTangent>,
    ),
) -> bool {
    let (base, _) = match split_graph_path(path) {
        Some(v) => v,
        None => return false,
    };
    match base {
        "transform.anchor_point" | "transform.position" | "transform.scale" => {
            let prop = match base {
                "transform.anchor_point" => &mut layer.transform.anchor_point,
                "transform.position" => &mut layer.transform.position,
                _ => &mut layer.transform.scale,
            };
            match find_keyframe_mut(prop.keyframes_mut(), at_s, tol) {
                Some(kf) => {
                    edit(
                        &mut kf.interpolation,
                        &mut kf.in_tangent,
                        &mut kf.out_tangent,
                    );
                    true
                }
                None => false,
            }
        }
        _ => with_graph_scalar(layer, path, |p| {
            match find_keyframe_mut(p.keyframes_mut(), at_s, tol) {
                Some(kf) => {
                    edit(
                        &mut kf.interpolation,
                        &mut kf.in_tangent,
                        &mut kf.out_tangent,
                    );
                    true
                }
                None => false,
            }
        })
        .unwrap_or(false),
    }
}

pub mod canvas_ops;
pub mod graph;
pub mod keyframes;
pub mod masks;
pub mod project_ops;
pub mod props;
pub mod session;
pub mod textpath;
impl Default for EditorState {
    fn default() -> Self {
        Self::new()
    }
}

/// Parse a numeric string or arithmetic expression into a final float value.
/// Supports:
/// - Plain numbers (e.g. "120", "-45.5")
/// - Unit suffixes (e.g. "75%", "100px", "45deg", "45°", "2s", "10f")
/// - Thousand commas (e.g. "1,920")
/// - Arithmetic expressions (e.g. "1920/2", "100 + 50", "50 * 2.5", "(100 + 20) * 3")
/// - Relative modifiers against `current` value (e.g. "+=50", "-=20", "*=2", "/=2", "*2", "/2")
pub fn parse_numeric_expression(text: &str, current: Option<f32>) -> Option<f32> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Check for relative modifiers first
    if let Some(rest) = trimmed.strip_prefix("+=") {
        let delta = parse_numeric_expression(rest, None)?;
        return Some(current.unwrap_or(0.0) + delta);
    }
    if let Some(rest) = trimmed.strip_prefix("-=") {
        let delta = parse_numeric_expression(rest, None)?;
        return Some(current.unwrap_or(0.0) - delta);
    }
    if let Some(rest) = trimmed.strip_prefix("*=") {
        let factor = parse_numeric_expression(rest, None)?;
        return Some(current.unwrap_or(1.0) * factor);
    }
    if let Some(rest) = trimmed.strip_prefix("/=") {
        let divisor = parse_numeric_expression(rest, None)?;
        if divisor.abs() < 1e-9 {
            return None;
        }
        return Some(current.unwrap_or(0.0) / divisor);
    }
    if let Some(rest) = trimmed.strip_prefix('*') {
        let factor = parse_numeric_expression(rest, None)?;
        return Some(current.unwrap_or(1.0) * factor);
    }
    if let Some(rest) = trimmed.strip_prefix('/') {
        let divisor = parse_numeric_expression(rest, None)?;
        if divisor.abs() < 1e-9 {
            return None;
        }
        return Some(current.unwrap_or(0.0) / divisor);
    }

    // Clean common units and punctuation
    let mut s = trimmed.to_lowercase().replace(',', "");
    let suffixes = [
        "px", "pt", "deg", "°", "rad", "fps", "frames", "frame", "sec", "s", "f", "%",
    ];
    for suffix in suffixes {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim_end().to_string();
            break;
        }
    }

    // Try evaluating as arithmetic expression
    if let Some(v) = evaluate_math_expression(&s) {
        return Some(v);
    }

    // Fallback: take leading numeric characters only if text does not contain operator symbols
    // (to prevent invalid expressions like "100 / 0" from being truncated to 100)
    if !s.contains('/') && !s.contains('*') && !s.contains('(') && !s.contains(')') {
        let numeric: String = s
            .chars()
            .take_while(|c| {
                c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+' || *c == 'e' || *c == 'E'
            })
            .collect();
        return numeric.parse::<f32>().ok();
    }

    None
}

#[derive(Debug, PartialEq, Clone)]
enum MathToken {
    Num(f32),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
}

fn tokenize_math(input: &str) -> Option<Vec<MathToken>> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '+' => {
                tokens.push(MathToken::Plus);
                i += 1;
            }
            '-' => {
                tokens.push(MathToken::Minus);
                i += 1;
            }
            '*' => {
                tokens.push(MathToken::Star);
                i += 1;
            }
            '/' => {
                tokens.push(MathToken::Slash);
                i += 1;
            }
            '(' => {
                tokens.push(MathToken::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(MathToken::RParen);
                i += 1;
            }
            '0'..='9' | '.' => {
                let start = i;
                let mut dot_seen = c == '.';
                i += 1;
                while i < chars.len() {
                    let next_c = chars[i];
                    if next_c.is_ascii_digit() {
                        i += 1;
                    } else if next_c == '.' && !dot_seen {
                        dot_seen = true;
                        i += 1;
                    } else if (next_c == 'e' || next_c == 'E') && i + 1 < chars.len() {
                        i += 1;
                        if chars[i] == '+' || chars[i] == '-' {
                            i += 1;
                        }
                        while i < chars.len() && chars[i].is_ascii_digit() {
                            i += 1;
                        }
                        break;
                    } else {
                        break;
                    }
                }
                let num_str: String = chars[start..i].iter().collect();
                let num = num_str.parse::<f32>().ok()?;
                tokens.push(MathToken::Num(num));
            }
            _ => return None,
        }
    }
    Some(tokens)
}

struct ExprParser<'a> {
    tokens: &'a [MathToken],
    pos: usize,
}

impl<'a> ExprParser<'a> {
    fn new(tokens: &'a [MathToken]) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> Option<&MathToken> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<&MathToken> {
        let t = self.tokens.get(self.pos);
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn parse_expression(&mut self) -> Option<f32> {
        let mut left = self.parse_term()?;
        while let Some(op) = self.peek() {
            match op {
                MathToken::Plus => {
                    self.next();
                    let right = self.parse_term()?;
                    left += right;
                }
                MathToken::Minus => {
                    self.next();
                    let right = self.parse_term()?;
                    left -= right;
                }
                _ => break,
            }
        }
        Some(left)
    }

    fn parse_term(&mut self) -> Option<f32> {
        let mut left = self.parse_factor()?;
        while let Some(op) = self.peek() {
            match op {
                MathToken::Star => {
                    self.next();
                    let right = self.parse_factor()?;
                    left *= right;
                }
                MathToken::Slash => {
                    self.next();
                    let right = self.parse_factor()?;
                    if right.abs() < 1e-9 {
                        return None;
                    }
                    left /= right;
                }
                _ => break,
            }
        }
        Some(left)
    }

    fn parse_factor(&mut self) -> Option<f32> {
        match self.peek() {
            Some(MathToken::Minus) => {
                self.next();
                let val = self.parse_factor()?;
                Some(-val)
            }
            Some(MathToken::Plus) => {
                self.next();
                self.parse_factor()
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<f32> {
        match self.next()? {
            MathToken::Num(n) => Some(*n),
            MathToken::LParen => {
                let val = self.parse_expression()?;
                if self.next() != Some(&MathToken::RParen) {
                    return None;
                }
                Some(val)
            }
            _ => None,
        }
    }
}

fn evaluate_math_expression(input: &str) -> Option<f32> {
    let tokens = tokenize_math(input)?;
    if tokens.is_empty() {
        return None;
    }
    let mut parser = ExprParser::new(&tokens);
    let result = parser.parse_expression()?;
    if parser.pos == tokens.len() {
        Some(result)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_preserves_all_fields_and_defaults_partials() {
        let dir = std::env::temp_dir().join(format!("motion_settings_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let s = AppSettings {
            theme: "light".to_string(),
            accent: "emerald".to_string(),
            preview_quality: "half".to_string(),
            snapping: false,
            timeline_full_width: true,
            overlays_enabled: false,
            graph_show_grid: false,
            tool_font_size: 72.0,
            tool_rotate_step: 45.0,
            tool_path_width: 4.0,
            tool_path_mode: "stroke".to_string(),
        };
        store_settings_to(&path, &s).expect("store settings");
        let back = load_settings_from(&path);
        assert_eq!(back.theme_mode(), ThemeMode::Light);
        assert_eq!(back.accent_idx(), 2);
        assert_eq!(back.quality(), PreviewQuality::Half);
        assert!(!back.snapping);
        assert!(back.timeline_full_width);
        assert!(!back.overlays_enabled);
        assert!(!back.graph_show_grid);
        assert_eq!(back.tool_font_size, 72.0);
        assert_eq!(back.tool_rotate_step, 45.0);
        assert_eq!(back.tool_path_width, 4.0);
        assert_eq!(back.path_mode(), PathDrawMode::Stroke);

        // store_theme_to updates only theme and preserves the rest.
        store_theme_to(&path, ThemeMode::Dark).expect("store theme");
        let after = load_settings_from(&path);
        assert_eq!(after.theme_mode(), ThemeMode::Dark);
        assert_eq!(after.accent, "emerald");
        assert_eq!(after.tool_path_mode, "stroke");

        // Partial/corrupt files fall back to defaults per field.
        std::fs::write(&path, r#"{"theme":"light","accent":"violet"}"#).unwrap();
        let partial = load_settings_from(&path);
        assert_eq!(partial.theme_mode(), ThemeMode::Light);
        assert_eq!(partial.accent_idx(), 1);
        assert_eq!(partial.quality(), PreviewQuality::Auto);
        assert!(partial.snapping);
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(load_settings_from(&path).theme_mode(), ThemeMode::Dark);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_write_replaces_existing_file_and_leaves_no_temp() {
        let dir = std::env::temp_dir().join(format!("motion_atomic_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        write_file_atomic(&path, "one").expect("first write");
        write_file_atomic(&path, "two").expect("replace write");
        assert_eq!(std::fs::read_to_string(&path).expect("read back"), "two");
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .expect("dir")
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(leftovers.len(), 1, "no temp file left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
