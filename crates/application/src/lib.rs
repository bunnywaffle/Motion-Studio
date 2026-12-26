pub(crate) mod audio;
pub(crate) mod color_editor;
pub(crate) mod modifier_graph_view;
pub(crate) mod panels;
pub use raster;
pub mod state;
pub(crate) mod video;
pub mod widgets;
use gpui_kit::base::ElementExt as _;
use state::{EditorState, EditorTool};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

pub use gpui_kit::base::{h_flex, v_flex, Positioner, StyledExt, TestSupportExt};
pub use gpui_kit::component::dock::{
    panel_handle, BasePanel, DockArea, DockLayout, DockPlacement, DockSkin, Panel, PanelStyle,
};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Root, Theme, ThemeMode, WindowExt};
use gpui_kit::*;

pub use panels::{
    AppPanels, CompositionPanel, CompositionViewerPanel, EffectsPanel, ProjectPanel,
    PropertiesPanel, TimelinePanel,
};

actions!(
    workspace,
    [
        TogglePlayback,
        SelectMoveTool,
        SelectHandTool,
        SelectRotateTool,
        SelectPenTool,
        SelectTextTool,
        CycleShapeTool,
        FitGraphView
    ]
);

pub struct AppView {
    state: Entity<EditorState>,
    dock_area: Entity<DockArea>,
    dock_skin: Rc<DockSkin>,
    panels: AppPanels,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
    _playback_task: Option<Task<()>>,
    /// Last spline-editor state the bottom dock height was fitted to.
    bottom_sized_for_spline: Option<bool>,
    /// Open top-level menu (File / Edit / About), if any.
    open_menu: Option<TopMenu>,
    /// About dialog visibility.
    show_about: bool,
    /// New-project dialog visibility.
    show_new_project: bool,
    /// Project settings / manager dialog visibility.
    pub show_project_manager: bool,
    /// App settings dialog visibility (theme + app-level options).
    pub show_settings: bool,
    /// Export dialog visibility + options.
    pub show_export: bool,
    pub export_format_idx: usize,
    pub export_busy: bool,
    pub export_progress: Option<(usize, usize)>,
    /// Last menu/file action note (saved path, errors).
    menu_note: Option<String>,
    /// Measured menubar button anchors (origin x, bottom y), captured
    /// every frame via on_prepaint; dropdowns position from these.
    menu_button_pos: HashMap<TopMenu, (f32, f32)>,
    /// Measured top-toolbar tool-slot anchor (origin x, bottom y) for the
    /// tool-group flyout overlay.
    tool_slot_pos: Option<(f32, f32)>,
}

impl AppView {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let state = cx.new(|_| EditorState::new());
        Self::new_with_state(state, window, cx)
    }

    pub fn new_with_state(state: Entity<EditorState>, window: &mut Window, cx: &mut App) -> Self {
        let (dock_area, dock_skin) = DockSkin::dock_area("workspace_dock", None, window, cx);
        dock_skin.set_panel_style(PanelStyle::TabBar, cx);
        let panels = AppPanels::new(state.clone(), cx);

        // Bind spacebar key to TogglePlayback only outside text inputs
        cx.bind_keys([KeyBinding::new("space", TogglePlayback, Some("!Input"))]);
        // One desktop command per tool (toolbar clicks dispatch the same
        // actions — see the root view's on_action handlers).
        cx.bind_keys([
            KeyBinding::new("v", SelectMoveTool, Some("!Input")),
            KeyBinding::new("h", SelectHandTool, Some("!Input")),
            KeyBinding::new("w", SelectRotateTool, Some("!Input")),
            KeyBinding::new("g", SelectPenTool, Some("!Input")),
            KeyBinding::new("t", SelectTextTool, Some("!Input")),
            KeyBinding::new("q", CycleShapeTool, Some("!Input")),
            KeyBinding::new("f", FitGraphView, Some("!Input")),
        ]);

        // Setup background 60Hz playback loop
        let loop_state = state.clone();
        let playback_task = cx.spawn(|cx: &mut AsyncApp| {
            let cx = cx.clone();
            let state = loop_state;
            async move {
                let mut last_instant = std::time::Instant::now();
                loop {
                    let is_playing = state.read_with(&cx, |editor, _| editor.is_playing);
                    if is_playing {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(16))
                            .await;
                        let now = std::time::Instant::now();
                        let dt = now - last_instant;
                        last_instant = now;
                        cx.update(|cx| {
                            state.update(cx, |editor, cx| {
                                if editor.is_playing {
                                    let changed = editor.tick(dt);
                                    if changed {
                                        cx.notify();
                                    }
                                }
                            });
                        });
                    } else {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(80))
                            .await;
                        last_instant = std::time::Instant::now();
                    }
                }
            }
        });

        // Left dock: Project / Assets
        let left_layout = DockLayout::tabs().panel_view(panel_handle(panels.project.clone()), cx);

        // Center dock: Composition Viewer
        let center_layout =
            DockLayout::tabs().panel_view(panel_handle(panels.composition.clone()), cx);

        // Right dock: Tab group containing Properties, Effects, Presets and
        // Plugins tabs (After Effects workspace layout)
        let right_layout = DockLayout::tabs()
            .panel_view(panel_handle(panels.properties.clone()), cx)
            .panel_view(panel_handle(panels.effects.clone()), cx)
            .panel_view(panel_handle(panels.presets.clone()), cx)
            .panel_view(panel_handle(panels.plugins.clone()), cx);

        // The three columns are splits inside the center tree, not Left/Right
        // dock rails, so the bottom dock (Timeline + node graph) spans the
        // full window width instead of only the center column. Panels still
        // drag between all four tab groups. Split handles eat ~20px per sized
        // child, so 300/330 render as roughly the old 280/300 rails.
        let workspace = DockLayout::h_split()
            .child(left_layout, Some(px(300.)))
            .child(center_layout, None)
            .child(right_layout, Some(px(330.)));

        // Bottom dock: Timeline. The dockable node graph opens here too, in
        // its own tab, and either tab can be dragged to another region.
        let bottom_layout =
            DockLayout::tabs().panel_view(panel_handle(panels.timeline.clone()), cx);

        dock_area.update(cx, |dock, cx| {
            dock.set_center(workspace, window, cx);

            dock.set_dock(DockPlacement::Bottom, bottom_layout, window, cx);
            dock.set_dock_size(DockPlacement::Bottom, px(260.), window, cx);
        });

        state.update(cx, |state, _| state.set_dock_area(&dock_area));

        let focus_handle = cx.focus_handle();

        // cx.on_action(|this, _: &TogglePlayback, cx| {});

        Self {
            state,
            dock_area,
            dock_skin,
            panels,
            focus_handle,
            _subscriptions: Vec::new(),
            _playback_task: Some(playback_task),
            bottom_sized_for_spline: None,
            open_menu: None,
            show_about: false,
            show_new_project: false,
            show_project_manager: false,
            show_settings: false,
            show_export: false,
            export_format_idx: 0,
            export_busy: false,
            export_progress: None,
            menu_note: None,
            menu_button_pos: HashMap::new(),
            tool_slot_pos: None,
        }
    }

    /// Snapshot of the live settings gathered from the app state + panels.
    pub(crate) fn current_settings(&self, cx: &App) -> state::AppSettings {
        let s = self.state.read(cx);
        let viewer = self.panels.viewer.read(cx);
        let timeline = self.panels.timeline.read(cx);
        state::AppSettings {
            theme: cx.theme().mode.name().to_string(),
            accent: state::ACCENT_NAMES[state::accent_index()].to_string(),
            preview_quality: s.preview_quality.name().to_string(),
            snapping: s.snapping,
            timeline_full_width: s.timeline_full_width,
            overlays_enabled: viewer.overlays_enabled,
            graph_show_grid: timeline.graph_show_grid,
            tool_font_size: s.tool_font_size,
            tool_rotate_step: s.tool_rotate_step,
            tool_path_width: s.tool_path_width,
            tool_path_mode: s.tool_path_mode.name().to_string(),
        }
    }

    /// Write the live settings to `settings.json` (best-effort).
    pub(crate) fn persist_settings(&self, cx: &App) {
        state::store_settings(&self.current_settings(cx));
    }

    /// Apply a settings snapshot to the editor state, viewer and timeline.
    pub(crate) fn apply_settings(&mut self, settings: &state::AppSettings, cx: &mut App) {
        state::set_accent_index(settings.accent_idx());
        let s = settings.clone();
        self.state.update(cx, |st, cx| {
            st.apply_settings(&s);
            cx.notify();
        });
        let overlays = settings.overlays_enabled;
        self.panels.viewer.update(cx, |v, cx| {
            v.overlays_enabled = overlays;
            cx.notify();
        });
        let grid = settings.graph_show_grid;
        self.panels.timeline.update(cx, |tl, cx| {
            tl.graph_show_grid = grid;
            cx.notify();
        });
    }

    /// Load persisted settings from disk and apply them (startup).
    pub(crate) fn load_persisted_settings(&mut self, cx: &mut App) {
        let settings = state::load_settings();
        self.apply_settings(&settings, cx);
    }

    pub fn state(&self) -> &Entity<EditorState> {
        &self.state
    }

    pub fn dock_area(&self) -> &Entity<DockArea> {
        &self.dock_area
    }

    pub fn dock_skin(&self) -> &Rc<DockSkin> {
        &self.dock_skin
    }

    pub fn panels(&self) -> &AppPanels {
        &self.panels
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }
}

// --- Top menu bar (File / Edit / About) ---

/// Top-level menu ids for the application menu bar.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum TopMenu {
    File,
    Edit,
    Composition,
    Layer,
    View,
    About,
}

impl TopMenu {
    fn label(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Edit => "Edit",
            Self::Composition => "Composition",
            Self::Layer => "Layer",
            Self::View => "View",
            Self::About => "About",
        }
    }

    fn menu_x(self) -> Pixels {
        match self {
            Self::File => px(8.),
            Self::Edit => px(50.),
            Self::Composition => px(92.),
            Self::Layer => px(178.),
            Self::View => px(226.),
            Self::About => px(270.),
        }
    }
}

/// Reset the project to a fresh untitled project.
fn request_new_project(app: &Entity<AppView>, state: &Entity<EditorState>, cx: &mut App) {
    let s = state.clone();
    let a = app.clone();
    s.update(cx, |s, cx| {
        s.new_project("Untitled Project");
        cx.notify();
    });
    a.update(cx, |a, cx| {
        a.open_menu = None;
        a.menu_note = Some("Created new project".to_string());
        cx.notify();
    });
}

/// Ask the OS for a project file to open (rfd on a worker thread so the
/// UI never blocks), then load it into the session.
fn request_open_project(app: &Entity<AppView>, state: &Entity<EditorState>, cx: &mut App) {
    let s_open = state.clone();
    let a_open = app.clone();
    cx.spawn(|cx: &mut AsyncApp| {
        let cx = cx.clone();
        async move {
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new()
                .name("file-dialog-worker".to_string())
                .stack_size(8 * 1024 * 1024)
                .spawn(move || {
                    let file = rfd::FileDialog::new()
                        .add_filter("Motion Project", &["json", "motion"])
                        .pick_file();
                    let _ = tx.send(file);
                });
            if let Ok(Some(path)) = rx.recv() {
                cx.update(|cx| {
                    s_open.update(cx, |s, cx| {
                        match s.load_project_from(&path) {
                            Ok(()) => {
                                a_open.update(cx, |a, cx| {
                                    a.menu_note = Some(format!(
                                        "Opened {}",
                                        path.file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("project")
                                    ));
                                    cx.notify();
                                });
                            }
                            Err(e) => {
                                a_open.update(cx, |a, cx| {
                                    a.menu_note = Some(format!("Open failed: {e}"));
                                    cx.notify();
                                });
                            }
                        }
                        cx.notify();
                    });
                });
            }
        }
    })
    .detach();
}

/// Ask the OS where to save the project, then save it.
fn request_save_project_as(app: &Entity<AppView>, state: &Entity<EditorState>, cx: &mut App) {
    let s_save = state.clone();
    let a_save = app.clone();
    let default_name = state
        .read(cx)
        .project_display_name()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();
    cx.spawn(|cx: &mut AsyncApp| {
        let cx = cx.clone();
        async move {
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new()
                .name("file-dialog-worker".to_string())
                .stack_size(8 * 1024 * 1024)
                .spawn(move || {
                    let file = rfd::FileDialog::new()
                        .add_filter("Motion Project", &["json", "motion"])
                        .set_file_name(format!("{default_name}.json"))
                        .save_file();
                    let _ = tx.send(file);
                });
            if let Ok(Some(path)) = rx.recv() {
                cx.update(|cx| {
                    s_save.update(cx, |s, cx| {
                        match s.save_project_to(&path) {
                            Ok(()) => {
                                a_save.update(cx, |a, cx| {
                                    a.menu_note = Some(format!(
                                        "Saved {}",
                                        path.file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("project")
                                    ));
                                    cx.notify();
                                });
                            }
                            Err(e) => {
                                a_save.update(cx, |a, cx| {
                                    a.menu_note = Some(format!("Save failed: {e}"));
                                    cx.notify();
                                });
                            }
                        }
                        cx.notify();
                    });
                });
            }
        }
    })
    .detach();
}

/// Save to the remembered path, or fall back to Save As for untitled work.
fn request_save_project(app: &Entity<AppView>, state: &Entity<EditorState>, cx: &mut App) {
    if state.read(cx).project_path.is_none() {
        request_save_project_as(app, state, cx);
        return;
    }
    let s_save = state.clone();
    let a_save = app.clone();
    s_save.update(cx, |s, cx| {
        match s.save_project() {
            Ok(()) => {
                a_save.update(cx, |a, cx| {
                    a.menu_note = Some(format!("Saved {}", s.project_display_name()));
                    cx.notify();
                });
            }
            Err(e) => {
                a_save.update(cx, |a, cx| {
                    a.menu_note = Some(format!("Save failed: {e}"));
                    cx.notify();
                });
            }
        }
        cx.notify();
    });
}

/// Ask the OS for a single media file to import (image, video, audio).
fn request_import_file(app: &Entity<AppView>, state: &Entity<EditorState>, cx: &mut App) {
    let s_import = state.clone();
    let a_import = app.clone();
    cx.spawn(|cx: &mut AsyncApp| {
        let cx = cx.clone();
        async move {
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new()
                .name("file-dialog-worker".to_string())
                .stack_size(8 * 1024 * 1024)
                .spawn(move || {
                    let file = rfd::FileDialog::new()
                        .add_filter(
                            "All Supported Media",
                            &[
                                "png", "jpg", "jpeg", "mp4", "mov", "webm", "wav", "mp3", "ogg",
                            ],
                        )
                        .add_filter("Images", &["png", "jpg", "jpeg"])
                        .add_filter("Videos", &["mp4", "mov", "webm"])
                        .add_filter("Audio", &["wav", "mp3", "ogg"])
                        .pick_file();
                    let _ = tx.send(file);
                });
            if let Ok(Some(path)) = rx.recv() {
                cx.update(|cx| {
                    s_import.update(cx, |s, cx| {
                        match s.import_media_file(path.clone()) {
                            Ok(_) => {
                                a_import.update(cx, |a, cx| {
                                    a.menu_note = Some(format!(
                                        "Imported {}",
                                        path.file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("media")
                                    ));
                                    cx.notify();
                                });
                            }
                            Err(e) => {
                                a_import.update(cx, |a, cx| {
                                    a.menu_note = Some(format!("Import failed: {e}"));
                                    cx.notify();
                                });
                            }
                        }
                        cx.notify();
                    });
                });
            }
        }
    })
    .detach();
}

/// Ask the OS for multiple media files to import.
fn request_import_multiple(app: &Entity<AppView>, state: &Entity<EditorState>, cx: &mut App) {
    let s_import = state.clone();
    let a_import = app.clone();
    cx.spawn(|cx: &mut AsyncApp| {
        let cx = cx.clone();
        async move {
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new()
                .name("file-dialog-worker".to_string())
                .stack_size(8 * 1024 * 1024)
                .spawn(move || {
                    let files = rfd::FileDialog::new()
                        .add_filter(
                            "All Supported Media",
                            &[
                                "png", "jpg", "jpeg", "mp4", "mov", "webm", "wav", "mp3", "ogg",
                            ],
                        )
                        .add_filter("Images", &["png", "jpg", "jpeg"])
                        .add_filter("Videos", &["mp4", "mov", "webm"])
                        .pick_files();
                    let _ = tx.send(files);
                });
            if let Ok(Some(paths)) = rx.recv() {
                if !paths.is_empty() {
                    cx.update(|cx| {
                        s_import.update(cx, |s, cx| {
                            match s.import_multiple_media_files(&paths) {
                                Ok(count) => {
                                    a_import.update(cx, |a, cx| {
                                        a.menu_note = Some(format!("Imported {count} files"));
                                        cx.notify();
                                    });
                                }
                                Err(e) => {
                                    a_import.update(cx, |a, cx| {
                                        a.menu_note = Some(format!("Import error: {e}"));
                                        cx.notify();
                                    });
                                }
                            }
                            cx.notify();
                        });
                    });
                }
            }
        }
    })
    .detach();
}

/// Ask the OS for a directory to recursively scan and import supported media.
fn request_import_folder(app: &Entity<AppView>, state: &Entity<EditorState>, cx: &mut App) {
    let s_import = state.clone();
    let a_import = app.clone();
    cx.spawn(|cx: &mut AsyncApp| {
        let cx = cx.clone();
        async move {
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new()
                .name("file-dialog-worker".to_string())
                .stack_size(8 * 1024 * 1024)
                .spawn(move || {
                    let folder = rfd::FileDialog::new().pick_folder();
                    let _ = tx.send(folder);
                });
            if let Ok(Some(folder)) = rx.recv() {
                cx.update(|cx| {
                    s_import.update(cx, |s, cx| {
                        match s.import_media_folder(&folder) {
                            Ok(count) => {
                                a_import.update(cx, |a, cx| {
                                    a.menu_note = Some(format!(
                                        "Imported {count} items from {}",
                                        folder
                                            .file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("folder")
                                    ));
                                    cx.notify();
                                });
                            }
                            Err(e) => {
                                a_import.update(cx, |a, cx| {
                                    a.menu_note = Some(format!("Import error: {e}"));
                                    cx.notify();
                                });
                            }
                        }
                        cx.notify();
                    });
                });
            }
        }
    })
    .detach();
}

/// Export the current frame as a PNG image.
fn request_export_frame(app: &Entity<AppView>, state: &Entity<EditorState>, cx: &mut App) {
    let s_export = state.clone();
    let a_export = app.clone();
    let cur_frame = state.read(cx).clock.current_frame();
    let default_name = format!("frame_{:04}.png", cur_frame);
    cx.spawn(|cx: &mut AsyncApp| {
        let cx = cx.clone();
        async move {
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new()
                .name("file-dialog-worker".to_string())
                .stack_size(8 * 1024 * 1024)
                .spawn(move || {
                    let file = rfd::FileDialog::new()
                        .add_filter("PNG Image (*.png)", &["png"])
                        .set_file_name(default_name)
                        .save_file();
                    let _ = tx.send(file);
                });
            if let Ok(Some(path)) = rx.recv() {
                cx.update(|cx| {
                    s_export.update(cx, |s, cx| {
                        match s.export_frame_as_png(&path) {
                            Ok(()) => {
                                a_export.update(cx, |a, cx| {
                                    a.menu_note = Some(format!(
                                        "Exported frame to {}",
                                        path.file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("frame.png")
                                    ));
                                    cx.notify();
                                });
                            }
                            Err(e) => {
                                a_export.update(cx, |a, cx| {
                                    a.menu_note = Some(format!("Export failed: {e}"));
                                    cx.notify();
                                });
                            }
                        }
                        cx.notify();
                    });
                });
            }
        }
    })
    .detach();
}

/// Quit application immediately.
fn request_quit() {
    std::process::exit(0);
}

/// Kick off a full-composition render on a background thread.
///
/// Nothing here blocks the UI: the native save dialog opens on its own worker
/// thread, frame rasterization runs on the background executor, and a foreground
/// poller copies progress out of an atomic pair every 120ms. The render thread
/// never touches gpui state directly — it only ever sees a cloned `Project` and
/// writes raw RGBA byte buffers.
fn request_export_run(app: &Entity<AppView>, state: &Entity<EditorState>, cx: &mut App) {
    if state.read(cx).active_composition().is_none() {
        app.update(cx, |a, cx| {
            a.menu_note = Some("Nothing to export: no composition".to_string());
            cx.notify();
        });
        return;
    }
    let s_run = state.clone();
    let a_run = app.clone();
    let a_poll = app.clone();
    let fmt_idx = app.read(cx).export_format_idx;
    let format = export::ExportFormat::all()
        .get(fmt_idx)
        .copied()
        .unwrap_or(export::ExportFormat::Mp4);
    let playhead = state.read(cx).clock.current_frame();
    let comp_name = state
        .read(cx)
        .active_composition()
        .map(|c| c.name.clone())
        .unwrap_or_else(|| "comp".to_string());
    let safe: String = comp_name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let default_name = format!("{safe}.{ext}", ext = format.extension());
    let is_still = format == export::ExportFormat::PngStill;
    // (done, total) — written by the render thread, read by the UI poller.
    let prog = Arc::new((AtomicUsize::new(0), AtomicUsize::new(1)));
    let prog_bg = prog.clone();
    let prog_ui = prog.clone();
    app.update(cx, |a, cx| {
        a.export_busy = true;
        a.export_progress = Some((0, 1));
        cx.notify();
    });
    // Foreground progress poller — exits as soon as the render clears busy.
    cx.spawn(move |cx: &mut AsyncApp| {
        let cx = cx.clone();
        async move {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(120))
                    .await;
                let busy = a_poll.read_with(&cx, |a, _| a.export_busy);
                if !busy {
                    break;
                }
                let done = prog_ui.0.load(Ordering::Relaxed);
                let total = prog_ui.1.load(Ordering::Relaxed).max(1);
                cx.update(|cx| {
                    a_poll.update(cx, |a, cx| {
                        a.export_progress = Some((done, total));
                        cx.notify();
                    });
                });
            }
        }
    })
    .detach();
    cx.spawn(move |cx: &mut AsyncApp| {
        let cx = cx.clone();
        async move {
            // Native dialog on a worker thread so the UI never blocks.
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new()
                .name("file-dialog-worker".to_string())
                .stack_size(8 * 1024 * 1024)
                .spawn(move || {
                    let dlg = rfd::FileDialog::new()
                        .set_title("Export Composition")
                        .add_filter(format.label(), &[format.extension()]);
                    let out = match format {
                        export::ExportFormat::PngSequence => {
                            dlg.set_file_name(&default_name).pick_folder()
                        }
                        _ => dlg.set_file_name(default_name).save_file(),
                    };
                    let _ = tx.send(out);
                });
            let dest = match rx.recv() {
                Ok(Some(p)) => p,
                _ => {
                    cx.update(|cx| {
                        a_run.update(cx, |a, cx| {
                            a.export_busy = false;
                            a.export_progress = None;
                            a.menu_note = Some("Export cancelled".to_string());
                            cx.notify();
                        });
                    });
                    return;
                }
            };
            let project = s_run.read_with(&cx, |s, _| (*s.project).clone());
            let comp_id = s_run.read_with(&cx, |s, _| s.active_comp_id.clone());
            let render = cx
                .background_executor()
                .spawn(async move {
                    // A still exports exactly the playhead frame; everything else
                    // renders the composition's full duration.
                    let (start, end) = if is_still {
                        (Some(playhead), Some(playhead))
                    } else {
                        (None, None)
                    };
                    let job = export::ExportJob {
                        comp_id: comp_id.clone(),
                        format,
                        output: dest,
                        start_frame: start,
                        end_frame: end,
                        gif_max_side: 640,
                        gif_fps: 15.0,
                    };
                    let cid = job.comp_id.clone();
                    let report = move |done: usize, total: usize| {
                        prog_bg.0.store(done, Ordering::Relaxed);
                        prog_bg.1.store(total.max(1), Ordering::Relaxed);
                    };
                    export::render_job(
                        &project,
                        &job,
                        |fr, _tc, w, h| EditorState::render_export_frame(&project, &cid, fr, w, h),
                        Some(&report),
                    )
                    .map_err(|e| e.to_string())
                })
                .await;
            cx.update(|cx| {
                a_run.update(cx, |a, cx| {
                    a.export_busy = false;
                    a.export_progress = None;
                    match render {
                        Ok(r) => {
                            let mut msg = format!(
                                "Exported {} frame{} to {}",
                                r.frames,
                                if r.frames == 1 { "" } else { "s" },
                                r.primary.display()
                            );
                            if let Some(n) = r.note {
                                msg.push_str(" (");
                                msg.push_str(&n);
                                msg.push(')');
                            }
                            a.menu_note = Some(msg);
                            a.show_export = false;
                        }
                        Err(e) => a.menu_note = Some(format!("Export failed: {e}")),
                    }
                    cx.notify();
                });
            });
        }
    })
    .detach();
}

/// One menu-bar dropdown item (label + optional shortcut hint).
fn menu_item<F>(
    id: String,
    label: String,
    hint: Option<String>,
    enabled: bool,
    cx: &App,
    on_pick: F,
) -> AnyElement
where
    F: Fn(&mut App) + 'static,
{
    let mut row = h_flex()
        .id(SharedString::from(id))
        .test_support()
        .px_2()
        .py_1()
        .rounded_sm()
        .items_center()
        .justify_between()
        .gap_4()
        .text_xs();
    if enabled {
        row = row
            .cursor_pointer()
            .text_color(cx.theme().foreground)
            .hover(|s| {
                s.bg(cx.theme().accent)
                    .text_color(cx.theme().accent_foreground)
            })
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                on_pick(cx);
            });
    } else {
        row = row.text_color(cx.theme().muted_foreground.opacity(0.5));
    }
    row.child(label)
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground.opacity(0.7))
                .child(hint.unwrap_or_default()),
        )
        .into_any_element()
}

/// Apply the workspace palette onto gpui_kit's global Theme for both Dark
/// and Light modes, so DockArea, TabBar, Buttons, Inputs, Comboboxes, and
/// Scrollbars share the exact same cohesive accent-aware aesthetic.
pub(crate) fn apply_stitch_theme(cx: &mut App) {
    let light = Theme::global(cx).mode != ThemeMode::Dark;
    panels::ae::set_light(light);
    let void_bg: Hsla = panels::ae::bg().into();
    let panel_bg: Hsla = panels::ae::panel().into();
    let bar_bg: Hsla = panels::ae::onyx().into();
    let well_bg: Hsla = panels::ae::control().into();
    let hover_bg: Hsla = panels::ae::hover().into();
    let active_bg: Hsla = panels::ae::c323238().into();
    let border_col: Hsla = panels::ae::border().into();
    let text_col: Hsla = panels::ae::text().into();
    let strong_fg: Hsla = panels::ae::white().into();
    let muted_col: Hsla = panels::ae::dim().into();
    let cyan: Hsla = panels::ae::accent().into();
    let cyan_hover: Hsla = panels::ae::timecode().into();
    let cyan_active: Hsla = panels::ae::c2563eb().into();
    let emerald: Hsla = panels::ae::green().into();
    let amber: Hsla = panels::ae::amber().into();
    let coral: Hsla = panels::ae::danger().into();
    let selection: Hsla = panels::ae::accent_border().into();
    let on_accent: Hsla = panels::ae::on_accent().into();

    {
        let theme = Theme::global_mut(cx);
        theme.radius = px(6.);
        theme.radius_lg = px(8.);
        theme.focus_ring = false;

        let c = &mut theme.colors;
        c.background = void_bg;
        c.foreground = text_col;
        c.secondary = panel_bg;
        c.secondary_hover = hover_bg;
        c.secondary_active = active_bg;
        c.secondary_foreground = text_col;
        c.muted = well_bg;
        c.muted_foreground = muted_col;
        c.border = border_col;
        c.input = border_col;
        c.ring = cyan;
        c.caret = cyan;
        c.selection = selection;

        c.primary = cyan;
        c.primary_hover = cyan_hover;
        c.primary_active = cyan_active;
        c.primary_foreground = on_accent;

        c.accent = hover_bg;
        c.accent_foreground = strong_fg;

        c.popover = panels::ae::c16161a().into();
        c.popover_foreground = text_col;

        c.tab_bar = bar_bg;
        c.tab = bar_bg;
        c.tab_foreground = muted_col;
        c.tab_active = well_bg;
        c.tab_active_foreground = strong_fg;

        c.title_bar = bar_bg;
        c.title_bar_border = border_col;
        c.status_bar = bar_bg;
        c.status_bar_border = border_col;

        c.button = well_bg;
        c.button_hover = hover_bg;
        c.button_active = active_bg;
        c.button_foreground = text_col;
        c.button_primary = cyan;
        c.button_primary_hover = cyan_hover;
        c.button_primary_active = cyan_active;
        c.button_primary_foreground = on_accent;
        c.button_secondary = well_bg;
        c.button_secondary_hover = hover_bg;
        c.button_secondary_active = active_bg;
        c.button_secondary_foreground = text_col;

        c.list = bar_bg;
        c.list_hover = well_bg;
        c.list_active = hover_bg;
        c.list_active_border = cyan;
        c.list_even = panel_bg;
        c.list_head = panel_bg;

        c.accordion = panel_bg;
        c.scrollbar = bar_bg;
        c.scrollbar_thumb = border_col;
        c.scrollbar_thumb_hover = panels::ae::c383840().into();
        c.slider_bar = cyan;
        c.slider_thumb = strong_fg;
        c.switch = border_col;
        c.switch_thumb = text_col;

        c.success = emerald;
        c.warning = amber;
        c.danger = coral;
        c.info = cyan;
        c.cyan = cyan;

        theme.tokens = gpui_kit::component::ThemeTokens::from(theme.colors);
    }
    Theme::sync_base(cx);
}

/// The File / Edit / About bar above the toolbar (Stitch Ergonomic Dark style).
fn render_menubar(
    app: &Entity<AppView>,
    open_menu: Option<TopMenu>,
    menu_note: Option<String>,
    state: &Entity<EditorState>,
    cx: &App,
) -> AnyElement {
    let proj_name = state.read(cx).project_display_name();

    let mut bar = h_flex()
        .id("top_menubar")
        .test_support()
        .w_full()
        .h(px(32.))
        .px_3()
        .gap_1()
        .items_center()
        .bg(panels::ae::onyx())
        .border_b_1()
        .border_color(panels::ae::border())
        .text_color(panels::ae::text());

    // Stitch Brand Pill: [ M ] Motion Studio [v24.2]
    bar = bar.child(
        h_flex()
            .gap_2()
            .items_center()
            .pr_3()
            .border_r_1()
            .border_color(panels::ae::border())
            .child(
                div()
                    .w(px(20.))
                    .h(px(20.))
                    .rounded_md()
                    .bg(panels::ae::accent())
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_bold()
                    .text_color(panels::ae::on_accent())
                    .child("M"),
            )
            .child(
                div()
                    .font_bold()
                    .text_xs()
                    .text_color(panels::ae::white())
                    .child("Motion Studio"),
            )
            .child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(panels::ae::control())
                    .border_1()
                    .border_color(panels::ae::border())
                    .text_xs()
                    .text_color(panels::ae::dim())
                    .child("v24.2"),
            ),
    );

    for menu in [
        TopMenu::File,
        TopMenu::Edit,
        TopMenu::Composition,
        TopMenu::Layer,
        TopMenu::View,
        TopMenu::About,
    ] {
        let a_toggle = app.clone();
        let a_bounds = app.clone();
        let is_open = open_menu == Some(menu);
        let mut btn = div()
            .id(SharedString::from(
                format!("menubar_{:?}", menu).to_lowercase(),
            ))
            .test_support()
            .cursor_pointer()
            .px_2()
            .py_1()
            .rounded_sm()
            .text_xs()
            .text_color(if is_open {
                panels::ae::white()
            } else {
                panels::ae::cc4c4cc()
            })
            .hover(|s| s.bg(panels::ae::hover()).text_color(panels::ae::white()))
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                a_toggle.update(cx, |this, cx| {
                    this.open_menu = if this.open_menu == Some(menu) {
                        None
                    } else {
                        Some(menu)
                    };
                    cx.notify();
                });
            })
            .on_prepaint(move |bounds, _window, cx| {
                let ox = bounds.origin.x / px(1.0);
                let bottom = (bounds.origin.y + bounds.size.height) / px(1.0);
                a_bounds.update(cx, |this, _cx| {
                    this.menu_button_pos.insert(menu, (ox, bottom));
                });
            })
            .child(menu.label());
        if is_open {
            btn = btn.bg(panels::ae::hover());
        }
        bar = bar.child(btn);
    }

    // Center: Project name + Autosaved indicator
    bar.child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .text_xs()
            .child(
                div()
                    .font_semibold()
                    .text_color(panels::ae::text())
                    .truncate()
                    .child(proj_name),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .bg(panels::ae::green_soft())
                    .border_1()
                    .border_color(panels::ae::green_border())
                    .child(
                        div()
                            .w(px(5.))
                            .h(px(5.))
                            .rounded_full()
                            .bg(panels::ae::green()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(panels::ae::green())
                            .child("Autosaved"),
                    ),
            ),
    )
    .child(
        h_flex()
            .gap_2()
            .items_center()
            .child(
                div()
                    .min_w_0()
                    .max_w(px(240.))
                    .truncate()
                    .text_xs()
                    .text_color(panels::ae::accent())
                    .child(menu_note.unwrap_or_default()),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .bg(panels::ae::control())
                    .border_1()
                    .border_color(panels::ae::border())
                    .text_xs()
                    .text_color(panels::ae::dim())
                    .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(
                        if crate::raster::gpu_accelerated() {
                            panels::ae::green()
                        } else {
                            panels::ae::amber()
                        },
                    ))
                    .child(div().child(if crate::raster::gpu_accelerated() {
                        "GPU: ON"
                    } else {
                        "GPU: OFF"
                    })),
            ),
    )
    .into_any_element()
}

/// Renders the dropdown items for the active menu.
fn render_menu_dropdown(
    menu: TopMenu,
    app: &Entity<AppView>,
    state: &Entity<EditorState>,
    cx: &App,
) -> AnyElement {
    let can_undo = state.read(cx).can_undo();
    let can_redo = state.read(cx).can_redo();
    let has_selection = state.read(cx).selected_layer_id.is_some();
    let recents: Vec<std::path::PathBuf> = state.read(cx).recent_projects.clone();

    let mut items = v_flex().gap_0p5().p_1().min_w(px(250.));
    match menu {
        TopMenu::File => {
            // --- New Group ---
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_new_project".to_string(),
                    "New Project".to_string(),
                    Some("Ctrl+N".to_string()),
                    true,
                    cx,
                    move |cx| {
                        request_new_project(&a, &s, cx);
                    },
                ));
            }
            {
                let a = app.clone();
                items = items.child(menu_item(
                    "menu_new_project_named".to_string(),
                    "New Project with Name…".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            this.show_new_project = true;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let a = app.clone();
                items = items.child(menu_item(
                    "menu_new_comp".to_string(),
                    "New Composition…".to_string(),
                    Some("Ctrl+K".to_string()),
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            this.show_project_manager = true;
                            cx.notify();
                        });
                    },
                ));
            }
            items = items.child(div().h(px(1.)).my_0p5().bg(cx.theme().border));

            // --- Open Group ---
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_open_project".to_string(),
                    "Open Project…".to_string(),
                    Some("Ctrl+O".to_string()),
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                        request_open_project(&a, &s, cx);
                    },
                ));
            }
            if recents.is_empty() {
                items = items.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground.opacity(0.6))
                        .child("No recent projects"),
                );
            } else {
                for (idx, path) in recents.iter().take(5).enumerate() {
                    let (a, s) = (app.clone(), state.clone());
                    let p = path.clone();
                    let label = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("project")
                        .to_string();
                    items = items.child(menu_item(
                        format!("menu_recent_{idx}"),
                        format!("  {label}"),
                        None,
                        true,
                        cx,
                        move |cx| {
                            let label_in = label.clone();
                            a.update(cx, |this, cx| {
                                this.open_menu = None;
                                cx.notify();
                            });
                            let p_in = p.clone();
                            let (a_in, s_in) = (a.clone(), s.clone());
                            s_in.update(cx, |s, cx| {
                                match s.load_project_from(&p_in) {
                                    Ok(()) => {
                                        a_in.update(cx, |a, cx| {
                                            a.menu_note = Some(format!("Opened {label_in}"));
                                            cx.notify();
                                        });
                                    }
                                    Err(e) => {
                                        a_in.update(cx, |a, cx| {
                                            a.menu_note = Some(format!("Open failed: {e}"));
                                            cx.notify();
                                        });
                                    }
                                }
                                cx.notify();
                            });
                        },
                    ));
                }
                {
                    let (a, s) = (app.clone(), state.clone());
                    items = items.child(menu_item(
                        "menu_clear_recents".to_string(),
                        "  Clear Recent Projects".to_string(),
                        None,
                        true,
                        cx,
                        move |cx| {
                            s.update(cx, |s, cx| {
                                s.clear_recent_projects();
                                cx.notify();
                            });
                            a.update(cx, |this, cx| {
                                this.open_menu = None;
                                this.menu_note = Some("Cleared recent projects".to_string());
                                cx.notify();
                            });
                        },
                    ));
                }
            }
            items = items.child(div().h(px(1.)).my_0p5().bg(cx.theme().border));

            // --- Save Group ---
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_save_project".to_string(),
                    "Save Project".to_string(),
                    Some("Ctrl+S".to_string()),
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                        request_save_project(&a, &s, cx);
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_save_as".to_string(),
                    "Save Project As…".to_string(),
                    Some("Ctrl+Shift+S".to_string()),
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                        request_save_project_as(&a, &s, cx);
                    },
                ));
            }
            items = items.child(div().h(px(1.)).my_0p5().bg(cx.theme().border));

            // --- Import Group ---
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_import_file".to_string(),
                    "Import File…".to_string(),
                    Some("Ctrl+I".to_string()),
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                        request_import_file(&a, &s, cx);
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_import_multiple".to_string(),
                    "Import Multiple Files…".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                        request_import_multiple(&a, &s, cx);
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_import_folder".to_string(),
                    "Import Folder…".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                        request_import_folder(&a, &s, cx);
                    },
                ));
            }
            items = items.child(div().h(px(1.)).my_0p5().bg(cx.theme().border));

            // --- Export Group ---
            {
                let a = app.clone();
                items = items.child(menu_item(
                    "menu_export_movie".to_string(),
                    "Export Composition…".to_string(),
                    Some("Ctrl+M".to_string()),
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            this.show_export = true;
                            this.export_progress = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_export_frame".to_string(),
                    "Export Current Frame As Image…".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                        request_export_frame(&a, &s, cx);
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_export_json".to_string(),
                    "Export Project JSON…".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                        request_save_project_as(&a, &s, cx);
                    },
                ));
            }
            items = items.child(div().h(px(1.)).my_0p5().bg(cx.theme().border));

            // --- Project Settings & Manager ---
            {
                let a = app.clone();
                items = items.child(menu_item(
                    "menu_project_manager".to_string(),
                    "Project Settings & Manager…".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            this.show_project_manager = true;
                            cx.notify();
                        });
                    },
                ));
            }
            items = items.child(div().h(px(1.)).my_0p5().bg(cx.theme().border));

            // --- Quit Section ---
            {
                items = items.child(menu_item(
                    "menu_quit".to_string(),
                    "Quit Motion Effect".to_string(),
                    Some("Ctrl+Q".to_string()),
                    true,
                    cx,
                    |_cx| {
                        request_quit();
                    },
                ));
            }
        }
        TopMenu::Edit => {
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_undo".to_string(),
                    "Undo".to_string(),
                    Some("Ctrl+Z".to_string()),
                    can_undo,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            s.undo();
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_redo".to_string(),
                    "Redo".to_string(),
                    Some("Ctrl+Y".to_string()),
                    can_redo,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            s.redo();
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            items = items.child(div().h(px(1.)).my_0p5().bg(cx.theme().border));
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_duplicate_layer".to_string(),
                    "Duplicate Layer".to_string(),
                    Some("Ctrl+D".to_string()),
                    has_selection,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            if let Some(id) = s.selected_layer_id.clone() {
                                let _ = s.duplicate_layer(&id);
                            }
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_delete_layer".to_string(),
                    "Delete Layer".to_string(),
                    Some("Del".to_string()),
                    has_selection,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            let _ = s.delete_selected_layer();
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            items = items.child(div().h(px(1.)).my_0p5().bg(cx.theme().border));
            {
                let a = app.clone();
                items = items.child(menu_item(
                    "menu_settings".to_string(),
                    "Settings…".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            this.show_settings = true;
                            cx.notify();
                        });
                    },
                ));
            }
        }
        TopMenu::Composition => {
            {
                let (a, s) = (app.clone(), state.clone());
                let playing = state.read(cx).is_playing;
                items = items.child(menu_item(
                    "menu_play_pause".to_string(),
                    if playing {
                        "Pause".to_string()
                    } else {
                        "Play".to_string()
                    },
                    Some("Space".to_string()),
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            s.toggle_playback();
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_step_back".to_string(),
                    "Step Back".to_string(),
                    Some("←".to_string()),
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            s.step_backward();
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_step_forward".to_string(),
                    "Step Forward".to_string(),
                    Some("→".to_string()),
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            s.step_forward();
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_go_start".to_string(),
                    "Go to Start".to_string(),
                    Some("Home".to_string()),
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            s.jump_to_start();
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_go_end".to_string(),
                    "Go to End".to_string(),
                    Some("End".to_string()),
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            s.jump_to_end();
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            items = items.child(div().h(px(1.)).my_0p5().bg(cx.theme().border));
            {
                let a = app.clone();
                items = items.child(menu_item(
                    "menu_project_manager2".to_string(),
                    "Project Settings & Manager…".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            this.show_project_manager = true;
                            cx.notify();
                        });
                    },
                ));
            }
        }
        TopMenu::Layer => {
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_new_solid".to_string(),
                    "New Solid".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            let _ = s.add_solid_layer(
                                "New Solid",
                                project::Color::from_rgba_u8(245, 158, 11, 255),
                                0,
                                0,
                            );
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_new_text".to_string(),
                    "New Text".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            let _ = s.add_text_layer("New Text", None);
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_new_null".to_string(),
                    "New Null Layer".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            let _ = s.add_null_layer(None);
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_new_rect".to_string(),
                    "New Rectangle".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            let _ = s.add_rectangle_shape_layer(300.0, 200.0, None);
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_new_ellipse".to_string(),
                    "New Ellipse".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            let _ = s.add_ellipse_shape_layer(150.0, 100.0, None);
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_new_adjustment".to_string(),
                    "New Adjustment Layer".to_string(),
                    None,
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            let _ = s.add_adjustment_layer(None);
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            items = items.child(div().h(px(1.)).my_0p5().bg(cx.theme().border));
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_layer_up".to_string(),
                    "Bring Forward".to_string(),
                    None,
                    has_selection,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            let _ = s.move_selected_layer_up();
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                items = items.child(menu_item(
                    "menu_layer_down".to_string(),
                    "Send Backward".to_string(),
                    None,
                    has_selection,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            let _ = s.move_selected_layer_down();
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
        }
        TopMenu::View => {
            {
                let (a, s) = (app.clone(), state.clone());
                let full = state.read(cx).timeline_full_width;
                items = items.child(menu_item(
                    "menu_timeline_width".to_string(),
                    if full {
                        "Timeline: Docked".to_string()
                    } else {
                        "Timeline: Full Width".to_string()
                    },
                    None,
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            s.toggle_timeline_full_width();
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                let graph = state.read(cx).spline_editor_open;
                items = items.child(menu_item(
                    "menu_graph_view".to_string(),
                    if graph {
                        "Timeline View".to_string()
                    } else {
                        "Graph (Splines) View".to_string()
                    },
                    None,
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            s.toggle_spline_editor();
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
            {
                let (a, s) = (app.clone(), state.clone());
                let current_q = state.read(cx).preview_quality;
                let next_q = match current_q {
                    crate::state::PreviewQuality::Full => crate::state::PreviewQuality::Half,
                    crate::state::PreviewQuality::Half => crate::state::PreviewQuality::Quarter,
                    crate::state::PreviewQuality::Quarter => crate::state::PreviewQuality::Auto,
                    crate::state::PreviewQuality::Auto => crate::state::PreviewQuality::Full,
                };
                let label = format!(
                    "Preview Quality: {} (Switch to {})",
                    current_q.label(),
                    next_q.label()
                );
                items = items.child(menu_item(
                    "menu_preview_quality".to_string(),
                    label,
                    None,
                    true,
                    cx,
                    move |cx| {
                        s.update(cx, |s, cx| {
                            s.set_preview_quality(next_q);
                            cx.notify();
                        });
                        a.update(cx, |this, cx| {
                            this.open_menu = None;
                            cx.notify();
                        });
                    },
                ));
            }
        }
        TopMenu::About => {
            let a = app.clone();
            items = items.child(menu_item(
                "menu_about".to_string(),
                "About Motion Effect".to_string(),
                None,
                true,
                cx,
                move |cx| {
                    a.update(cx, |this, cx| {
                        this.open_menu = None;
                        this.show_about = true;
                        cx.notify();
                    });
                },
            ));
        }
    }
    items.into_any_element()
}

/// Small pill button used by the Settings dialog (active = filled accent).
fn settings_pill<F>(
    id: String,
    label: &'static str,
    active: bool,
    cx: &App,
    on_click: F,
) -> AnyElement
where
    F: Fn(&mut Window, &mut App) + 'static,
{
    div()
        .id(SharedString::from(id))
        .test_support()
        .cursor_pointer()
        .px_2p5()
        .py_1()
        .rounded_sm()
        .border_1()
        .text_xs()
        .font_semibold()
        .bg(if active {
            cx.theme().primary
        } else {
            cx.theme().muted
        })
        .border_color(if active {
            cx.theme().primary
        } else {
            cx.theme().border
        })
        .text_color(if active {
            cx.theme().primary_foreground
        } else {
            cx.theme().foreground
        })
        .hover(|s| {
            s.bg(cx.theme().accent)
                .text_color(cx.theme().accent_foreground)
        })
        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
            on_click(window, cx);
        })
        .child(label)
        .into_any_element()
}

fn render_toolbar(
    state: &Entity<EditorState>,
    app: &Entity<AppView>,
    cx: &App,
) -> impl IntoElement {
    use crate::state::EditorTool;
    let s_read = state.read(cx);
    let active_tool = s_read.active_tool;
    let fill = s_read.tool_solid_color;
    let fill_hex = fill.to_hex_rgb();
    let snapping = s_read.snapping;
    let is_full_width = s_read.timeline_full_width;
    let s_snap = state.clone();
    let s_full = state.clone();

    // Stitch chrome tokens
    let bar_bg = panels::ae::panel();
    let ctl_bg = panels::ae::control();
    let hov_bg = panels::ae::hover();
    let bdr_col = panels::ae::border();
    let txt_col = panels::ae::text();
    let dim_col = panels::ae::dim();
    let accent = panels::ae::accent();

    let tools = [
        (
            EditorTool::Move,
            gpui_kit::assets::IconName::Move,
            "V",
            "Selection (V)",
        ),
        (
            EditorTool::Hand,
            gpui_kit::assets::IconName::Hand,
            "H",
            "Hand (H)",
        ),
        (
            EditorTool::Rotate,
            gpui_kit::assets::IconName::RotateCw,
            "W",
            "Rotate (W)",
        ),
        (
            EditorTool::Pen,
            gpui_kit::assets::IconName::Pen,
            "G",
            "Pen (G)",
        ),
        (
            EditorTool::Text,
            gpui_kit::assets::IconName::Type,
            "T",
            "Text (T)",
        ),
    ];
    // Grouped Shape slot: one button for all 5 variants (rectangle /
    // ellipse / triangle / polygon / star). Left-click selects (again =
    // next variant, same as `Q`); right-click opens the variant flyout.
    // Variant memory + open flag live on EditorState, shared with the
    // viewer tool strip's group slot.
    let shown_shape = if active_tool.is_shape_tool() {
        active_tool
    } else {
        s_read.last_shape_tool
    };
    let shape_selected = active_tool.is_shape_tool();

    let (active_tool_name, active_tool_key) = match active_tool {
        EditorTool::Move => ("Selection", "V"),
        EditorTool::Hand => ("Hand", "H"),
        EditorTool::Rotate => ("Rotate", "W"),
        EditorTool::Pen => ("Pen", "G"),
        EditorTool::Text => ("Text", "T"),
        EditorTool::ShapeRect => ("Rectangle", "Q"),
        EditorTool::ShapeEllipse => ("Ellipse", "Q"),
        EditorTool::ShapeTriangle => ("Triangle", "Q"),
        EditorTool::ShapePolygon => ("Polygon", "Q"),
        EditorTool::ShapeStar => ("Star", "Q"),
    };
    let next_tool = match active_tool {
        EditorTool::Move => EditorTool::Hand,
        EditorTool::Hand => EditorTool::Rotate,
        EditorTool::Rotate => EditorTool::Pen,
        EditorTool::Pen => EditorTool::Text,
        EditorTool::Text => EditorTool::ShapeRect,
        EditorTool::ShapeRect => EditorTool::ShapeEllipse,
        EditorTool::ShapeEllipse => EditorTool::ShapeTriangle,
        EditorTool::ShapeTriangle => EditorTool::ShapePolygon,
        EditorTool::ShapePolygon => EditorTool::ShapeStar,
        EditorTool::ShapeStar => EditorTool::Move,
    };
    let s_cycler = state.clone();

    let mut tool_buttons = h_flex().gap_1().items_center();
    for (tool, icon, _key, _label) in tools {
        let is_selected = active_tool == tool;
        let s_set = state.clone();
        tool_buttons = tool_buttons.child(
            div()
                .id(format!("top_tool_btn_{}", tool.label().to_lowercase()))
                .test_support()
                .cursor_pointer()
                .w(px(28.))
                .h(px(28.))
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .bg(if is_selected {
                    panels::ae::accent_soft()
                } else {
                    panels::ae::transparent()
                })
                .border_1()
                .border_color(if is_selected {
                    accent
                } else {
                    panels::ae::transparent()
                })
                .text_color(if is_selected { accent } else { dim_col })
                .hover(|s| {
                    if is_selected {
                        s
                    } else {
                        s.bg(hov_bg).text_color(txt_col)
                    }
                })
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    s_set.update(cx, |s, cx| {
                        s.set_tool(tool);
                        cx.notify();
                    });
                })
                .child(
                    div()
                        .w(px(16.))
                        .h(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon),
                ),
        );
    }

    // Grouped Shape slot (same group as the viewer strip): badge tick marks
    // it as a group; the flyout drops below the bar.
    {
        let s_click = state.clone();
        let s_rclick = state.clone();
        let a_slot_bounds = app.clone();
        let slot = div()
            .id("top_tool_btn_shape")
            .test_support()
            .relative()
            .cursor_pointer()
            .w(px(28.))
            .h(px(28.))
            .rounded_md()
            .flex()
            .items_center()
            .justify_center()
            .bg(if shape_selected {
                panels::ae::accent_soft()
            } else {
                panels::ae::transparent()
            })
            .border_1()
            .border_color(if shape_selected {
                accent
            } else {
                panels::ae::transparent()
            })
            .text_color(if shape_selected { accent } else { dim_col })
            .hover(|s| {
                if shape_selected {
                    s
                } else {
                    s.bg(hov_bg).text_color(txt_col)
                }
            })
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                s_click.update(cx, |s, cx| {
                    s.cycle_shape_tool();
                    cx.notify();
                });
            })
            .on_mouse_down(MouseButton::Right, move |_event, _window, cx| {
                s_rclick.update(cx, |s, cx| {
                    s.tool_flyout = !s.tool_flyout;
                    cx.notify();
                });
            })
            .on_prepaint(move |bounds, _window, cx| {
                let ox = bounds.origin.x / px(1.0);
                let bottom = (bounds.origin.y + bounds.size.height) / px(1.0);
                a_slot_bounds.update(cx, |this, _cx| {
                    this.tool_slot_pos = Some((ox, bottom));
                });
            })
            .child(
                div()
                    .w(px(16.))
                    .h(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(shown_shape.icon()),
            )
            .child(
                div()
                    .absolute()
                    .right(px(1.))
                    .bottom(px(0.))
                    .text_size(px(7.))
                    .child("▾"),
            );
        tool_buttons = tool_buttons.child(slot);
    }

    // Quick-add (relocated from the removed viewer strip): creates a layer
    // of the active tool type at the viewport center.
    {
        let s_add = state.clone();
        tool_buttons = tool_buttons.child(
            div()
                .id("quick_add_center_button")
                .test_support()
                .cursor_pointer()
                .w(px(28.))
                .h(px(28.))
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .text_color(dim_col)
                .hover(|s| s.bg(hov_bg).text_color(txt_col))
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    s_add.update(cx, |s, cx| {
                        match s.active_tool {
                            EditorTool::Text => {
                                let _ = s.add_text_layer("New Text", None);
                            }
                            EditorTool::ShapeRect => {
                                let _ = s.add_rectangle_shape_layer(400.0, 300.0, None);
                            }
                            EditorTool::ShapeEllipse => {
                                let _ = s.add_ellipse_shape_layer(150.0, 150.0, None);
                            }
                            tool if tool.is_shape_tool() => {
                                let r = 150.0;
                                let (name, path) = match tool {
                                    EditorTool::ShapeTriangle => {
                                        ("Triangle Shape", project::Path::triangle(0.0, 0.0, r))
                                    }
                                    EditorTool::ShapeStar => {
                                        ("Star Shape", project::Path::star(0.0, 0.0, r, r * 0.5, 5))
                                    }
                                    _ => ("Polygon Shape", project::Path::polygon(0.0, 0.0, r, 6)),
                                };
                                let _ = s.add_path_shape_layer(name, path, None);
                            }
                            EditorTool::Pen => {
                                let _ = s.add_pen_point(project::Vec2::ZERO);
                            }
                            _ => {
                                let _ = s.add_solid_layer("New Solid", s.tool_solid_color, 0, 0);
                            }
                        }
                        cx.notify();
                    });
                })
                .child(
                    div()
                        .w(px(16.))
                        .h(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(gpui_kit::assets::IconName::Plus),
                ),
        );
    }

    h_flex()
        .id("top_toolbar")
        .test_support()
        .w_full()
        .h(px(38.))
        .px_3()
        .gap_3()
        .border_b_1()
        .border_color(bdr_col)
        .bg(bar_bg)
        .items_center()
        .justify_between()
        .text_xs()
        .text_color(txt_col)
        .child(
            h_flex()
                .gap_2p5()
                .items_center()
                // Dedicated Squircle Tool Buttons
                .child(tool_buttons)
                .child(div().w(px(1.)).h(px(18.)).bg(bdr_col))
                // Active tool indicator pill (maintaining existing test id and cycler functionality)
                .child(
                    div()
                        .id("active_tool_pill")
                        .test_support()
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(ctl_bg)
                        .border_1()
                        .border_color(bdr_col)
                        .hover(|s| s.bg(hov_bg))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_cycler.update(cx, |s, cx| {
                                s.set_tool(next_tool);
                                cx.notify();
                            });
                        })
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .child(div().text_color(dim_col).child("Tool:"))
                                .child(
                                    div()
                                        .font_medium()
                                        .text_color(accent)
                                        .child(format!("{active_tool_name} ({active_tool_key})")),
                                ),
                        ),
                )
                .child(div().w(px(1.)).h(px(18.)).bg(bdr_col))
                // Default Solid Fill indicator
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(ctl_bg)
                        .border_1()
                        .border_color(bdr_col)
                        .text_color(dim_col)
                        .child(div().child("Solid Fill:"))
                        .child(
                            div()
                                .w(px(14.))
                                .h(px(14.))
                                .rounded_sm()
                                .bg(Rgba {
                                    r: fill.r,
                                    g: fill.g,
                                    b: fill.b,
                                    a: 1.0,
                                })
                                .border_1()
                                .border_color(panels::ae::c36363c()),
                        )
                        .child(div().font_medium().text_color(txt_col).child(fill_hex)),
                ),
        )
        .child(
            h_flex()
                .gap_2()
                .items_center()
                // Snapping Magnet Toggle
                .child(
                    div()
                        .id("snapping_toggle")
                        .test_support()
                        .cursor_pointer()
                        .px_2p5()
                        .py_1()
                        .rounded_md()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .bg(if snapping {
                            panels::ae::accent_soft()
                        } else {
                            ctl_bg
                        })
                        .border_1()
                        .border_color(if snapping { accent } else { bdr_col })
                        .text_color(if snapping { accent } else { txt_col })
                        .hover(|s| s.bg(hov_bg))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_snap.update(cx, |s, cx| {
                                s.toggle_snapping();
                                cx.notify();
                            });
                        })
                        .child(
                            div()
                                .w(px(14.))
                                .h(px(14.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(gpui_kit::assets::IconName::Magnet),
                        )
                        .child("Snapping"),
                )
                .child(
                    div()
                        .id("toggle_timeline_full_width_button")
                        .test_support()
                        .cursor_pointer()
                        .px_2p5()
                        .py_1()
                        .rounded_md()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .bg(if is_full_width {
                            panels::ae::accent_soft()
                        } else {
                            ctl_bg
                        })
                        .border_1()
                        .border_color(if is_full_width { accent } else { bdr_col })
                        .text_color(if is_full_width { accent } else { txt_col })
                        .hover(|s| s.bg(hov_bg))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_full.update(cx, |s, cx| {
                                s.toggle_timeline_full_width();
                                cx.notify();
                            });
                        })
                        .child(
                            div()
                                .w(px(14.))
                                .h(px(14.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if is_full_width {
                                    gpui_kit::assets::IconName::Minimize2
                                } else {
                                    gpui_kit::assets::IconName::Maximize2
                                }),
                        )
                        .child(if is_full_width {
                            "Timeline: Full Width"
                        } else {
                            "Timeline: Docked"
                        }),
                ),
        )
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state_key = self.state.clone();
        let app_key = cx.entity().clone();
        let toolbar = render_toolbar(&self.state, &app_key, cx);
        let menubar = render_menubar(
            &cx.entity(),
            self.open_menu,
            self.menu_note.clone(),
            &self.state,
            cx,
        );

        // Responsive workspace: side columns are fixed-pixel splits inside the
        // center tree (the Bottom dock below them spans the full width).
        let vw = (window.bounds().size.width / px(1.0)).round() as i32;
        let vh = (window.bounds().size.height / px(1.0)).round() as i32;

        // The spline/graph editor needs headroom its chrome (header +
        // legend + ruler + 180px plot + easing row) doesn't fit in the
        // 260px timeline dock, so grow the bottom dock while it is open.
        // Only on change, so a user's manual dock resize is preserved.
        let spline_open = self.state.read(cx).spline_editor_open;
        if self.bottom_sized_for_spline != Some(spline_open) {
            self.bottom_sized_for_spline = Some(spline_open);
            let h = if spline_open { px(440.) } else { px(260.) };
            self.dock_area.update(cx, |dock, cx| {
                dock.set_dock_size(DockPlacement::Bottom, h, &mut *window, cx);
            });
        }

        let close_key = cx.entity().clone();
        let new_name_input: Entity<InputState> =
            window.use_keyed_state("new_project_name", cx, |window, cx| {
                InputState::new(window, cx)
            });
        // Centered modal dialogs (About, New Project) via viewport-clamped
        // deferred positioning — same infrastructure as context menus.
        let vw_f = vw as f32;
        let vh_f = vh as f32;
        let mut dialogs: Vec<AnyElement> = Vec::new();

        // Render open menubar dropdown as a deferred overlay above all workspace panels and canvas
        if let Some(menu) = self.open_menu {
            let menu_pos = match self.menu_button_pos.get(&menu) {
                Some((x, bottom)) => point(px(*x), px(*bottom)),
                None => point(menu.menu_x(), px(30.)),
            };
            let a_dismiss = cx.entity().clone();
            // Full-window transparent backdrop (starting below menubar) so clicking outside dismisses menu
            dialogs.push(
                deferred(
                    Positioner::corner(Anchor::TopLeft, point(px(0.), px(30.)))
                        .margin(px(0.))
                        .child(div().id("menu_dismiss_backdrop").size_full().on_mouse_down(
                            MouseButton::Left,
                            move |_event, _window, cx| {
                                a_dismiss.update(cx, |this, cx| {
                                    this.open_menu = None;
                                    cx.notify();
                                });
                            },
                        )),
                )
                .into_any_element(),
            );
            // Dropdown menu container with occlude so clicks inside execute menu actions
            let dropdown_content = render_menu_dropdown(menu, &cx.entity(), &self.state, cx);
            dialogs.push(
                deferred(
                    Positioner::corner(Anchor::TopLeft, menu_pos)
                        .margin(px(0.))
                        .occlude()
                        .child(
                            div()
                                .id(SharedString::from(
                                    format!("dropdown_{:?}", menu).to_lowercase(),
                                ))
                                .test_support()
                                .min_w(px(250.))
                                .bg(cx.theme().background)
                                .border_1()
                                .border_color(cx.theme().border)
                                .rounded_md()
                                .shadow_lg()
                                .p_1()
                                .child(dropdown_content),
                        ),
                )
                .into_any_element(),
            );
        }
        if self.state.read(cx).tool_flyout {
            let fly_pos = self.tool_slot_pos.unwrap_or((190.0, 68.0));
            let a_dismiss = cx.entity().clone();
            dialogs.push(
                deferred(
                    Positioner::corner(Anchor::TopLeft, point(px(0.), px(0.)))
                        .margin(px(0.))
                        .child(div().id("tool_flyout_backdrop").size_full().on_mouse_down(
                            MouseButton::Left,
                            move |_event, _window, cx| {
                                a_dismiss.update(cx, |this, cx| {
                                    this.state.update(cx, |s, cx| {
                                        s.tool_flyout = false;
                                        cx.notify();
                                    });
                                    cx.notify();
                                });
                            },
                        )),
                )
                .into_any_element(),
            );
            let s_pick = self.state.clone();
            let mut rows = div()
                .id("top_flyout")
                .test_support()
                .min_w(px(160.))
                .rounded_md()
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().popover)
                .text_color(cx.theme().popover_foreground)
                .shadow_lg()
                .p_1()
                .flex()
                .flex_col()
                .gap_0p5();
            for tool in EditorTool::SHAPE_TOOLS {
                let picked = *tool;
                let s_row = s_pick.clone();
                rows = rows.child(
                    div()
                        .id(format!("top_flyout_{}", picked.label().to_lowercase()))
                        .test_support()
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_sm()
                        .hover(|s| {
                            s.bg(cx.theme().accent)
                                .text_color(cx.theme().accent_foreground)
                        })
                        .child(picked.icon())
                        .child(picked.label().to_string())
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            s_row.update(cx, |s, cx| {
                                s.set_tool(picked);
                                cx.notify();
                            });
                        }),
                );
            }
            dialogs.push(
                deferred(
                    Positioner::corner(Anchor::TopLeft, point(px(fly_pos.0), px(fly_pos.1 + 4.0)))
                        .margin(px(0.))
                        .occlude()
                        .child(rows),
                )
                .into_any_element(),
            );
        }
        if self.show_about {
            let a_close = cx.entity().clone();
            let dlg_pos = point(
                px((vw_f - 320.0).max(8.0) / 2.0),
                px((vh_f - 260.0).max(8.0) / 2.0),
            );
            dialogs.push(
                deferred(
                    Positioner::corner(Anchor::TopLeft, dlg_pos)
                        .margin(px(8.))
                        .occlude()
                        .child(
                            div()
                                .id("about_dialog")
                                .test_support()
                                .w(px(320.))
                                .bg(cx.theme().background)
                                .border_1()
                                .border_color(cx.theme().border)
                                .rounded_md()
                                .shadow_lg()
                                .p_4()
                                .child(
                                    v_flex()
                                        .gap_2()
                                        .child(div().font_bold().text_sm().child("Motion Effect"))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(format!("Version {}", env!("CARGO_PKG_VERSION"))),
                                        )
                                        .child(
                                            div().text_xs().child(
                                                "Motion graphics, visual effects, and compositing: CPU raster viewport, transform gizmo, keyframe spline editor, Shader Lab shaders, and 31 GPU-validated effects.",
                                            ),
                                        )
                                        .child(
                                            div()
                                                .cursor_pointer()
                                                .px_3()
                                                .py_1()
                                                .rounded_sm()
                                                .bg(cx.theme().primary)
                                                .text_color(cx.theme().primary_foreground)
                                                .text_xs()
                                                .font_semibold()
                                                .hover(|s| s.bg(cx.theme().accent).text_color(cx.theme().accent_foreground))
                                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                    a_close.update(cx, |this, cx| {
                                                        this.show_about = false;
                                                        cx.notify();
                                                    });
                                                })
                                                .child("Close"),
                                        ),
                                ),
                        ),
                )
                .into_any_element(),
            );
        }
        if self.show_settings {
            let a_close = cx.entity().clone();
            let a_reset = cx.entity().clone();
            let a_persist = cx.entity().clone();
            let st = self.state.clone();
            let viewer = self.panels.viewer.clone();
            let timeline = self.panels.timeline.clone();
            let current_dark = cx.theme().mode == ThemeMode::Dark;
            let accent_now = crate::state::accent_index();
            let quality_now = st.read(cx).preview_quality;
            let snapping_now = st.read(cx).snapping;
            let full_width_now = st.read(cx).timeline_full_width;
            let overlays_now = viewer.read(cx).overlays_enabled;
            let grid_now = timeline.read(cx).graph_show_grid;
            let font_now = st.read(cx).tool_font_size;
            let rotate_now = st.read(cx).tool_rotate_step;
            let path_mode_now = st.read(cx).tool_path_mode;
            let path_width_now = st.read(cx).tool_path_width;
            let dlg_h = (vh_f - 48.0).max(260.0);
            let dlg_pos = point(
                px((vw_f - 520.0).max(0.0) / 2.0),
                px((vh_f - dlg_h).max(0.0) / 2.0),
            );

            let theme_option = |id: &'static str,
                                label: &'static str,
                                mode: ThemeMode,
                                active: bool,
                                a_pick: Entity<AppView>| {
                settings_pill(id.to_string(), label, active, cx, move |window, cx| {
                    Theme::change(mode, Some(window), cx);
                    apply_stitch_theme(cx);
                    a_pick.update(cx, |this, cx| {
                        this.persist_settings(cx);
                        this.menu_note = Some(format!("Theme: {mode:?}"));
                        cx.notify();
                    });
                })
            };

            // Theme switcher pills.
            let theme_row = h_flex()
                .gap_2()
                .child(theme_option(
                    "settings_theme_dark",
                    "Dark",
                    ThemeMode::Dark,
                    current_dark,
                    a_close.clone(),
                ))
                .child(theme_option(
                    "settings_theme_light",
                    "Light",
                    ThemeMode::Light,
                    !current_dark,
                    a_close.clone(),
                ));

            // Accent swatches.
            let mut accent_row = h_flex().gap_2().items_center();
            for (idx, name) in crate::state::ACCENT_NAMES.iter().enumerate() {
                let a_pick = a_close.clone();
                let active = accent_now == idx;
                accent_row = accent_row.child(
                    div()
                        .id(SharedString::from(format!("settings_accent_{name}")))
                        .test_support()
                        .cursor_pointer()
                        .w(px(22.))
                        .h(px(22.))
                        .rounded_full()
                        .bg(panels::ae::accent_swatch(idx))
                        .border_2()
                        .border_color(if active {
                            cx.theme().foreground
                        } else {
                            cx.theme().border
                        })
                        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                            crate::state::set_accent_index(idx);
                            let mode = Theme::global(cx).mode;
                            Theme::change(mode, Some(window), cx);
                            apply_stitch_theme(cx);
                            a_pick.update(cx, |this, cx| {
                                this.persist_settings(cx);
                                this.menu_note = Some(format!("Accent: {name}"));
                                cx.notify();
                            });
                        }),
                );
            }

            // Preview quality pills.
            let mut quality_row = h_flex().gap_1p5().flex_wrap();
            for q in [
                crate::state::PreviewQuality::Full,
                crate::state::PreviewQuality::Half,
                crate::state::PreviewQuality::Quarter,
                crate::state::PreviewQuality::Auto,
            ] {
                let s_q = st.clone();
                let a_q = a_close.clone();
                quality_row = quality_row.child(settings_pill(
                    format!("settings_quality_{}", q.name()),
                    q.label(),
                    quality_now == q,
                    cx,
                    move |_window, cx| {
                        s_q.update(cx, |s, cx| {
                            s.set_preview_quality(q);
                            cx.notify();
                        });
                        a_q.update(cx, |this, cx| {
                            this.persist_settings(cx);
                            cx.notify();
                        });
                    },
                ));
            }

            // Overlays toggle.
            let overlay_row = h_flex()
                .gap_1p5()
                .child({
                    let v_on = viewer.clone();
                    let a_on = a_close.clone();
                    settings_pill(
                        "settings_overlays_on".to_string(),
                        "Shown",
                        overlays_now,
                        cx,
                        move |_window, cx| {
                            v_on.update(cx, |v, cx| {
                                v.overlays_enabled = true;
                                cx.notify();
                            });
                            a_on.update(cx, |this, cx| {
                                this.persist_settings(cx);
                                cx.notify();
                            });
                        },
                    )
                })
                .child({
                    let v_off = viewer.clone();
                    let a_off = a_close.clone();
                    settings_pill(
                        "settings_overlays_off".to_string(),
                        "Hidden",
                        !overlays_now,
                        cx,
                        move |_window, cx| {
                            v_off.update(cx, |v, cx| {
                                v.overlays_enabled = false;
                                cx.notify();
                            });
                            a_off.update(cx, |this, cx| {
                                this.persist_settings(cx);
                                cx.notify();
                            });
                        },
                    )
                });

            // Snapping toggle.
            let snap_row = h_flex()
                .gap_1p5()
                .child({
                    let s_on = st.clone();
                    let a_on = a_close.clone();
                    settings_pill(
                        "settings_snapping_on".to_string(),
                        "On",
                        snapping_now,
                        cx,
                        move |_window, cx| {
                            s_on.update(cx, |s, cx| {
                                s.snapping = true;
                                cx.notify();
                            });
                            a_on.update(cx, |this, cx| {
                                this.persist_settings(cx);
                                cx.notify();
                            });
                        },
                    )
                })
                .child({
                    let s_off = st.clone();
                    let a_off = a_close.clone();
                    settings_pill(
                        "settings_snapping_off".to_string(),
                        "Off",
                        !snapping_now,
                        cx,
                        move |_window, cx| {
                            s_off.update(cx, |s, cx| {
                                s.snapping = false;
                                cx.notify();
                            });
                            a_off.update(cx, |this, cx| {
                                this.persist_settings(cx);
                                cx.notify();
                            });
                        },
                    )
                });

            // Timeline full-width toggle.
            let full_row = h_flex()
                .gap_1p5()
                .child({
                    let s_on = st.clone();
                    let a_on = a_close.clone();
                    settings_pill(
                        "settings_timeline_full_on".to_string(),
                        "On",
                        full_width_now,
                        cx,
                        move |_window, cx| {
                            s_on.update(cx, |s, cx| {
                                s.timeline_full_width = true;
                                cx.notify();
                            });
                            a_on.update(cx, |this, cx| {
                                this.persist_settings(cx);
                                cx.notify();
                            });
                        },
                    )
                })
                .child({
                    let s_off = st.clone();
                    let a_off = a_close.clone();
                    settings_pill(
                        "settings_timeline_full_off".to_string(),
                        "Off",
                        !full_width_now,
                        cx,
                        move |_window, cx| {
                            s_off.update(cx, |s, cx| {
                                s.timeline_full_width = false;
                                cx.notify();
                            });
                            a_off.update(cx, |this, cx| {
                                this.persist_settings(cx);
                                cx.notify();
                            });
                        },
                    )
                });

            // Graph grid toggle.
            let grid_row = h_flex()
                .gap_1p5()
                .child({
                    let t_on = timeline.clone();
                    let a_on = a_close.clone();
                    settings_pill(
                        "settings_graph_grid_on".to_string(),
                        "Shown",
                        grid_now,
                        cx,
                        move |_window, cx| {
                            t_on.update(cx, |t, cx| {
                                t.graph_show_grid = true;
                                cx.notify();
                            });
                            a_on.update(cx, |this, cx| {
                                this.persist_settings(cx);
                                cx.notify();
                            });
                        },
                    )
                })
                .child({
                    let t_off = timeline.clone();
                    let a_off = a_close.clone();
                    settings_pill(
                        "settings_graph_grid_off".to_string(),
                        "Hidden",
                        !grid_now,
                        cx,
                        move |_window, cx| {
                            t_off.update(cx, |t, cx| {
                                t.graph_show_grid = false;
                                cx.notify();
                            });
                            a_off.update(cx, |this, cx| {
                                this.persist_settings(cx);
                                cx.notify();
                            });
                        },
                    )
                });

            // Rotate step pills.
            let mut rotate_row = h_flex().gap_1p5().flex_wrap();
            for (step, label) in [
                (5.0f32, "5\u{00b0}"),
                (15.0, "15\u{00b0}"),
                (30.0, "30\u{00b0}"),
                (45.0, "45\u{00b0}"),
                (90.0, "90\u{00b0}"),
            ] {
                let s_r = st.clone();
                let a_r = a_close.clone();
                rotate_row = rotate_row.child(settings_pill(
                    format!("settings_rotate_{step:.0}"),
                    label,
                    (rotate_now - step).abs() < 0.01,
                    cx,
                    move |_window, cx| {
                        s_r.update(cx, |s, cx| {
                            s.tool_rotate_step = step;
                            cx.notify();
                        });
                        a_r.update(cx, |this, cx| {
                            this.persist_settings(cx);
                            cx.notify();
                        });
                    },
                ));
            }

            // Pen path mode pills.
            let mut path_mode_row = h_flex().gap_1p5().flex_wrap();
            for mode in [
                crate::state::PathDrawMode::Fill,
                crate::state::PathDrawMode::Stroke,
                crate::state::PathDrawMode::Both,
            ] {
                let s_p = st.clone();
                let a_p = a_close.clone();
                let label = match mode {
                    crate::state::PathDrawMode::Fill => "Fill",
                    crate::state::PathDrawMode::Stroke => "Stroke",
                    crate::state::PathDrawMode::Both => "Fill + Stroke",
                };
                path_mode_row = path_mode_row.child(settings_pill(
                    format!("settings_path_mode_{}", mode.name()),
                    label,
                    path_mode_now == mode,
                    cx,
                    move |_window, cx| {
                        s_p.update(cx, |s, cx| {
                            s.tool_path_mode = mode;
                            cx.notify();
                        });
                        a_p.update(cx, |this, cx| {
                            this.persist_settings(cx);
                            cx.notify();
                        });
                    },
                ));
            }

            // Pen path width pills.
            let mut path_width_row = h_flex().gap_1p5().flex_wrap();
            for (width, label) in [
                (1.0f32, "1 px"),
                (2.0, "2 px"),
                (4.0, "4 px"),
                (8.0, "8 px"),
            ] {
                let s_w = st.clone();
                let a_w = a_close.clone();
                path_width_row = path_width_row.child(settings_pill(
                    format!("settings_path_width_{width:.0}"),
                    label,
                    (path_width_now - width).abs() < 0.01,
                    cx,
                    move |_window, cx| {
                        s_w.update(cx, |s, cx| {
                            s.tool_path_width = width;
                            cx.notify();
                        });
                        a_w.update(cx, |this, cx| {
                            this.persist_settings(cx);
                            cx.notify();
                        });
                    },
                ));
            }

            // New text size pills.
            let mut font_row = h_flex().gap_1p5().flex_wrap();
            for (size, label) in [
                (24.0f32, "24"),
                (36.0, "36"),
                (48.0, "48"),
                (72.0, "72"),
                (96.0, "96"),
            ] {
                let s_f = st.clone();
                let a_f = a_close.clone();
                font_row = font_row.child(settings_pill(
                    format!("settings_font_size_{size:.0}"),
                    label,
                    (font_now - size).abs() < 0.01,
                    cx,
                    move |_window, cx| {
                        s_f.update(cx, |s, cx| {
                            s.tool_font_size = size;
                            cx.notify();
                        });
                        a_f.update(cx, |this, cx| {
                            this.persist_settings(cx);
                            cx.notify();
                        });
                    },
                ));
            }

            let setting_row = |label: &'static str, control: AnyElement| {
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(div().text_xs().child(label))
                    .child(control)
                    .into_any_element()
            };
            let section_title = |title: &'static str| {
                div()
                    .text_size(px(10.))
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child(title)
            };

            dialogs.push(
                deferred(
                    Positioner::corner(Anchor::TopLeft, dlg_pos)
                        .margin(px(8.))
                        .occlude()
                        .child(
                            div()
                                .id("settings_dialog")
                                .test_support()
                                .w(px(520.))
                                .max_h(px(dlg_h))
                                .overflow_y_scroll()
                                .bg(cx.theme().background)
                                .border_1()
                                .border_color(cx.theme().border)
                                .rounded_md()
                                .shadow_lg()
                                .p_4()
                                .text_color(cx.theme().foreground)
                                .child(
                                    v_flex()
                                        .gap_3()
                                        .child(
                                            h_flex()
                                                .w_full()
                                                .items_center()
                                                .justify_between()
                                                .child(div().font_bold().text_sm().child("Settings"))
                                                .child(
                                                    h_flex()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .id("settings_reset")
                                                                .test_support()
                                                                .cursor_pointer()
                                                                .px_2p5()
                                                                .py_1()
                                                                .rounded_sm()
                                                                .border_1()
                                                                .border_color(cx.theme().border)
                                                                .text_xs()
                                                                .font_semibold()
                                                                .hover(|s| {
                                                                    s.bg(cx.theme().accent).text_color(
                                                                        cx.theme().accent_foreground,
                                                                    )
                                                                })
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    move |_event, window, cx| {
                                                                        let defaults =
                                                                            crate::state::AppSettings::default();
                                                                        a_reset.update(cx, |this, cx| {
                                                                            this.apply_settings(&defaults, cx);
                                                                            Theme::change(
                                                                                defaults.theme_mode(),
                                                                                Some(window),
                                                                                cx,
                                                                            );
                                                                            apply_stitch_theme(cx);
                                                                            this.persist_settings(cx);
                                                                            this.menu_note = Some(
                                                                                "Settings reset to defaults"
                                                                                    .to_string(),
                                                                            );
                                                                            cx.notify();
                                                                        });
                                                                    },
                                                                )
                                                                .child("Reset"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("settings_close")
                                                                .test_support()
                                                                .cursor_pointer()
                                                                .px_2p5()
                                                                .py_1()
                                                                .rounded_sm()
                                                                .bg(cx.theme().primary)
                                                                .text_color(cx.theme().primary_foreground)
                                                                .text_xs()
                                                                .font_semibold()
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    move |_event, _window, cx| {
                                                                        a_persist.update(
                                                                            cx,
                                                                            |this, cx| {
                                                                                this.persist_settings(cx);
                                                                                this.show_settings = false;
                                                                                cx.notify();
                                                                            },
                                                                        );
                                                                    },
                                                                )
                                                                .child("Close"),
                                                        ),
                                                ),
                                        )
                                        // Appearance
                                        .child(
                                            v_flex()
                                                .gap_2()
                                                .child(section_title("Appearance"))
                                                .child(setting_row("Theme", theme_row.into_any_element()))
                                                .child(setting_row(
                                                    "Accent Color",
                                                    accent_row.into_any_element(),
                                                )),
                                        )
                                        .child(div().h(px(1.)).bg(cx.theme().border))
                                        // Viewport
                                        .child(
                                            v_flex()
                                                .gap_2()
                                                .child(section_title("Viewport"))
                                                .child(setting_row(
                                                    "Preview Quality",
                                                    quality_row.into_any_element(),
                                                ))
                                                .child(setting_row(
                                                    "Overlays & Gizmos",
                                                    overlay_row.into_any_element(),
                                                )),
                                        )
                                        .child(div().h(px(1.)).bg(cx.theme().border))
                                        // Editing
                                        .child(
                                            v_flex()
                                                .gap_2()
                                                .child(section_title("Editing"))
                                                .child(setting_row(
                                                    "Snapping",
                                                    snap_row.into_any_element(),
                                                ))
                                                .child(setting_row(
                                                    "Timeline Full Width",
                                                    full_row.into_any_element(),
                                                ))
                                                .child(setting_row(
                                                    "Graph Editor Grid",
                                                    grid_row.into_any_element(),
                                                )),
                                        )
                                        .child(div().h(px(1.)).bg(cx.theme().border))
                                        // Tools
                                        .child(
                                            v_flex()
                                                .gap_2()
                                                .child(section_title("Tool Defaults"))
                                                .child(setting_row(
                                                    "Rotate Step",
                                                    rotate_row.into_any_element(),
                                                ))
                                                .child(setting_row(
                                                    "Pen Path Mode",
                                                    path_mode_row.into_any_element(),
                                                ))
                                                .child(setting_row(
                                                    "Pen Path Width",
                                                    path_width_row.into_any_element(),
                                                ))
                                                .child(setting_row(
                                                    "New Text Size",
                                                    font_row.into_any_element(),
                                                )),
                                        ),
                                ),
                        ),
                )
                .into_any_element(),
            );
        }
        if self.show_new_project {
            let a_create = cx.entity().clone();
            let a_cancel = cx.entity().clone();
            let s_create = self.state.clone();
            let input_create = new_name_input.clone();
            let dlg_pos = point(
                px((vw_f - 320.0).max(8.0) / 2.0),
                px((vh_f - 200.0).max(8.0) / 2.0),
            );
            dialogs.push(
                deferred(
                    Positioner::corner(Anchor::TopLeft, dlg_pos)
                        .margin(px(8.))
                        .occlude()
                        .child(
                            div()
                                .id("new_project_dialog")
                                .test_support()
                                .w(px(320.))
                                .bg(cx.theme().background)
                                .border_1()
                                .border_color(cx.theme().border)
                                .rounded_md()
                                .shadow_lg()
                                .p_4()
                                .child(
                                    v_flex()
                                        .gap_2()
                                        .child(div().font_bold().text_sm().child("New Project"))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child("Name the project (a fresh 1080p composition is included):"),
                                        )
                                        .child(Input::new(&new_name_input).id("new_project_name_input").w_full())
                                        .child(
                                            h_flex()
                                                .gap_2()
                                                .justify_end()
                                                .child(
                                                    div()
                                                        .id("new_project_create")
                                                        .test_support()
                                                        .cursor_pointer()
                                                        .px_3()
                                                        .py_1()
                                                        .rounded_sm()
                                                        .bg(cx.theme().primary)
                                                        .text_color(cx.theme().primary_foreground)
                                                        .text_xs()
                                                        .font_semibold()
                                                        .hover(|s| s.bg(cx.theme().accent).text_color(cx.theme().accent_foreground))
                                                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                            let name = input_create.read(cx).value().to_string();
                                                            s_create.update(cx, |s, cx| {
                                                                s.new_project(&name);
                                                                cx.notify();
                                                            });
                                                            a_create.update(cx, |this, cx| {
                                                                this.show_new_project = false;
                                                                this.menu_note = Some("New project created".to_string());
                                                                cx.notify();
                                                            });
                                                        })
                                                        .child("Create"),
                                                )
                                                .child(
                                                    div()
                                                        .cursor_pointer()
                                                        .px_3()
                                                        .py_1()
                                                        .rounded_sm()
                                                        .bg(cx.theme().muted)
                                                        .text_color(cx.theme().muted_foreground)
                                                        .text_xs()
                                                        .hover(|s| s.bg(cx.theme().accent).text_color(cx.theme().accent_foreground))
                                                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                            a_cancel.update(cx, |this, cx| {
                                                                this.show_new_project = false;
                                                                cx.notify();
                                                            });
                                                        })
                                                        .child("Cancel"),
                                                ),
                                        ),
                                ),
                        ),
                )
                .into_any_element(),
            );
        }
        if self.show_project_manager {
            let a_close = cx.entity().clone();
            let dlg_w = 520.0f32;
            let dlg_h = 560.0f32;
            let dlg_pos = point(
                px((vw_f - dlg_w).max(8.0) / 2.0),
                px((vh_f - dlg_h).max(8.0) / 2.0),
            );

            let pm_name_inp: Entity<InputState> =
                window.use_keyed_state("pm_new_comp_name", cx, |window, cx| {
                    let mut st = InputState::new(window, cx);
                    st.set_value("Comp 2", window, cx);
                    st
                });
            let pm_w_inp: Entity<InputState> =
                window.use_keyed_state("pm_new_comp_w", cx, |window, cx| {
                    let mut st = InputState::new(window, cx);
                    st.set_value("1920", window, cx);
                    st
                });
            let pm_h_inp: Entity<InputState> =
                window.use_keyed_state("pm_new_comp_h", cx, |window, cx| {
                    let mut st = InputState::new(window, cx);
                    st.set_value("1080", window, cx);
                    st
                });
            let pm_fps_inp: Entity<InputState> =
                window.use_keyed_state("pm_new_comp_fps", cx, |window, cx| {
                    let mut st = InputState::new(window, cx);
                    st.set_value("30", window, cx);
                    st
                });
            let pm_dur_inp: Entity<InputState> =
                window.use_keyed_state("pm_new_comp_dur", cx, |window, cx| {
                    let mut st = InputState::new(window, cx);
                    st.set_value("10.0", window, cx);
                    st
                });

            let pm_act_w_inp: Entity<InputState> =
                window.use_keyed_state("pm_act_w", cx, |window, cx| {
                    let mut st = InputState::new(window, cx);
                    st.set_value("1920", window, cx);
                    st
                });
            let pm_act_h_inp: Entity<InputState> =
                window.use_keyed_state("pm_act_h", cx, |window, cx| {
                    let mut st = InputState::new(window, cx);
                    st.set_value("1080", window, cx);
                    st
                });
            let pm_act_fps_inp: Entity<InputState> =
                window.use_keyed_state("pm_act_fps", cx, |window, cx| {
                    let mut st = InputState::new(window, cx);
                    st.set_value("30", window, cx);
                    st
                });
            let pm_act_dur_inp: Entity<InputState> =
                window.use_keyed_state("pm_act_dur", cx, |window, cx| {
                    let mut st = InputState::new(window, cx);
                    st.set_value("5.0", window, cx);
                    st
                });

            let s_r = self.state.read(cx);
            let proj_name = s_r.project.name.clone();
            let comps = s_r.project.compositions.clone();
            let active_id = s_r.active_comp_id.clone();
            let asset_count = s_r.project.assets.len();
            let active_comp = s_r.active_composition().cloned();

            let mut comp_rows = v_flex().gap_1p5().w_full();
            for comp in &comps {
                let is_active = comp.id == active_id;
                let c_id = comp.id.clone();
                let s_sw = self.state.clone();
                let s_del = self.state.clone();
                let a_sw = cx.entity().clone();
                let a_del = cx.entity().clone();

                let mut row = h_flex()
                    .w_full()
                    .p_2()
                    .rounded_sm()
                    .items_center()
                    .justify_between()
                    .border_1()
                    .border_color(if is_active {
                        cx.theme().primary
                    } else {
                        cx.theme().border
                    })
                    .bg(if is_active {
                        cx.theme().muted
                    } else {
                        cx.theme().secondary
                    });

                row = row.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .text_xs()
                                .font_semibold()
                                .bg(if is_active {
                                    cx.theme().primary
                                } else {
                                    cx.theme().muted
                                })
                                .text_color(if is_active {
                                    cx.theme().primary_foreground
                                } else {
                                    cx.theme().muted_foreground
                                })
                                .child(if is_active { "ACTIVE" } else { "COMP" }),
                        )
                        .child(
                            v_flex()
                                .gap_0p5()
                                .child(
                                    div()
                                        .font_semibold()
                                        .text_xs()
                                        .text_color(cx.theme().foreground)
                                        .child(comp.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!(
                                            "{}×{} • {:.0} fps • {:.1}s • {} layers",
                                            comp.width,
                                            comp.height,
                                            comp.frame_rate,
                                            comp.duration.seconds(),
                                            comp.layers.len()
                                        )),
                                ),
                        ),
                );

                let mut actions = h_flex().gap_1p5().items_center();
                if !is_active {
                    actions = actions.child(
                        div()
                            .id(SharedString::from(format!("pm_switch_{}", c_id)))
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .bg(cx.theme().primary)
                            .text_color(cx.theme().primary_foreground)
                            .text_xs()
                            .font_semibold()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                let cid = c_id.clone();
                                s_sw.update(cx, |s, cx| {
                                    s.set_active_composition(&cid);
                                    cx.notify();
                                });
                                a_sw.update(cx, |_this, cx| cx.notify());
                            })
                            .child("Switch To"),
                    );
                }
                if comps.len() > 1 {
                    let c_id_del = comp.id.clone();
                    actions = actions.child(
                        div()
                            .id(SharedString::from(format!("pm_delete_{}", c_id_del)))
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .bg(cx.theme().muted)
                            .text_color(panels::ae::danger())
                            .text_xs()
                            .hover(|s| {
                                s.bg(panels::ae::danger())
                                    .text_color(panels::ae::on_accent())
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                let cid = c_id_del.clone();
                                s_del.update(cx, |s, cx| {
                                    let _ = s.delete_composition(&cid);
                                    cx.notify();
                                });
                                a_del.update(cx, |_this, cx| cx.notify());
                            })
                            .child("Delete"),
                    );
                }
                row = row.child(actions);
                comp_rows = comp_rows.child(row);
            }

            let s_new_1080 = self.state.clone();
            let s_new_4k = self.state.clone();
            let s_new_sq = self.state.clone();
            let s_new_custom = self.state.clone();
            let a_new = cx.entity().clone();

            dialogs.push(
                deferred(
                    Positioner::corner(Anchor::TopLeft, dlg_pos)
                        .margin(px(8.))
                        .occlude()
                        .child(
                            div()
                                .id("project_manager_dialog")
                                .test_support()
                                .w(px(580.0))
                                .max_h(px(640.0))
                                .overflow_y_scroll()
                                .bg(cx.theme().background)
                                .border_1()
                                .border_color(cx.theme().border)
                                .rounded_md()
                                .shadow_lg()
                                .p_4()
                                .child(
                                    v_flex()
                                        .gap_3()
                                        .child(
                                            h_flex()
                                                .justify_between()
                                                .items_center()
                                                .child(
                                                    h_flex()
                                                        .gap_1p5()
                                                        .items_center()
                                                        .font_bold()
                                                        .text_sm()
                                                        .child(div().w(px(16.)).h(px(16.)).flex().items_center().justify_center().child(gpui_kit::assets::IconName::SlidersHorizontal))
                                                        .child("Project Settings & Manager")
                                                )
                                                .child(
                                                    div()
                                                        .id("pm_close_x")
                                                        .test_support()
                                                        .cursor_pointer()
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_sm()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .hover(|s| s.bg(cx.theme().muted).text_color(cx.theme().foreground))
                                                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                                            a_close.update(cx, |this, cx| {
                                                                this.show_project_manager = false;
                                                                cx.notify();
                                                            });
                                                        })
                                                        .child("✕")
                                                )
                                        )
                                        .child(
                                            v_flex()
                                                .gap_1p5()
                                                .p_2p5()
                                                .rounded_md()
                                                .bg(cx.theme().secondary)
                                                .border_1()
                                                .border_color(cx.theme().border)
                                                .child(
                                                    h_flex()
                                                        .justify_between()
                                                        .items_center()
                                                        .child(div().text_xs().font_semibold().text_color(cx.theme().foreground).child(format!("Project: {proj_name}")))
                                                        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(format!("{asset_count} Assets • {} Compositions", comps.len())))
                                                )
                                        )
                                        .child(
                                            v_flex()
                                                .gap_2()
                                                .child(
                                                    div().text_xs().font_semibold().text_color(cx.theme().foreground).child("Compositions")
                                                )
                                                .child(comp_rows)
                                                .child(
                                                    v_flex()
                                                        .gap_2()
                                                        .p_2()
                                                        .rounded_sm()
                                                        .bg(cx.theme().muted.opacity(0.3))
                                                        .border_1()
                                                        .border_color(cx.theme().border)
                                                        .child(
                                                            h_flex()
                                                                .gap_1p5()
                                                                .items_center()
                                                                .text_xs()
                                                                .child(div().font_semibold().text_color(cx.theme().foreground).child("+ Quick Presets:"))
                                                                .child(
                                                                    div()
                                                                        .id("pm_create_1080p")
                                                                        .test_support()
                                                                        .cursor_pointer()
                                                                        .px_2()
                                                                        .py_0p5()
                                                                        .rounded_sm()
                                                                        .bg(cx.theme().muted)
                                                                        .hover(|s| s.bg(cx.theme().primary).text_color(cx.theme().primary_foreground))
                                                                        .on_mouse_down(MouseButton::Left, {
                                                                            let a = a_new.clone();
                                                                            move |_event, _window, cx| {
                                                                                s_new_1080.update(cx, |s, cx| {
                                                                                    let num = s.project.compositions.len() + 1;
                                                                                    let _ = s.create_composition(&format!("Comp {num} (1080p)"), 1920, 1080, 30.0, 5.0);
                                                                                    cx.notify();
                                                                                });
                                                                                a.update(cx, |_this, cx| cx.notify());
                                                                            }
                                                                        })
                                                                        .child("1080p 30fps")
                                                                )
                                                                .child(
                                                                    div()
                                                                        .id("pm_create_4k")
                                                                        .test_support()
                                                                        .cursor_pointer()
                                                                        .px_2()
                                                                        .py_0p5()
                                                                        .rounded_sm()
                                                                        .bg(cx.theme().muted)
                                                                        .hover(|s| s.bg(cx.theme().primary).text_color(cx.theme().primary_foreground))
                                                                        .on_mouse_down(MouseButton::Left, {
                                                                            let a = a_new.clone();
                                                                            move |_event, _window, cx| {
                                                                                s_new_4k.update(cx, |s, cx| {
                                                                                    let num = s.project.compositions.len() + 1;
                                                                                    let _ = s.create_composition(&format!("Comp {num} (4K)"), 3840, 2160, 60.0, 5.0);
                                                                                    cx.notify();
                                                                                });
                                                                                a.update(cx, |_this, cx| cx.notify());
                                                                            }
                                                                        })
                                                                        .child("4K 60fps")
                                                                )
                                                                .child(
                                                                    div()
                                                                        .id("pm_create_square")
                                                                        .test_support()
                                                                        .cursor_pointer()
                                                                        .px_2()
                                                                        .py_0p5()
                                                                        .rounded_sm()
                                                                        .bg(cx.theme().muted)
                                                                        .hover(|s| s.bg(cx.theme().primary).text_color(cx.theme().primary_foreground))
                                                                        .on_mouse_down(MouseButton::Left, {
                                                                            let a = a_new.clone();
                                                                            move |_event, _window, cx| {
                                                                                s_new_sq.update(cx, |s, cx| {
                                                                                    let num = s.project.compositions.len() + 1;
                                                                                    let _ = s.create_composition(&format!("Comp {num} (Square)"), 1080, 1080, 30.0, 5.0);
                                                                                    cx.notify();
                                                                                });
                                                                                a.update(cx, |_this, cx| cx.notify());
                                                                            }
                                                                        })
                                                                        .child("Square 1:1")
                                                                )
                                                        )
                                                        .child(
                                                            h_flex()
                                                                .gap_1p5()
                                                                .items_center()
                                                                .text_xs()
                                                                .child(div().text_color(cx.theme().muted_foreground).child("Custom:"))
                                                                .child(Input::new(&pm_name_inp).id("pm_custom_name_input").w(px(100.)))
                                                                .child(Input::new(&pm_w_inp).id("pm_custom_w_input").w(px(55.)))
                                                                .child(div().text_color(cx.theme().muted_foreground).child("×"))
                                                                .child(Input::new(&pm_h_inp).id("pm_custom_h_input").w(px(55.)))
                                                                .child(div().text_color(cx.theme().muted_foreground).child("fps:"))
                                                                .child(Input::new(&pm_fps_inp).id("pm_custom_fps_input").w(px(45.)))
                                                                .child(div().text_color(cx.theme().muted_foreground).child("dur:"))
                                                                .child(Input::new(&pm_dur_inp).id("pm_custom_dur_input").w(px(45.)))
                                                                .child(
                                                                    div()
                                                                        .id("pm_create_custom")
                                                                        .test_support()
                                                                        .cursor_pointer()
                                                                        .px_2()
                                                                        .py_1()
                                                                        .rounded_sm()
                                                                        .bg(cx.theme().primary)
                                                                        .text_color(cx.theme().primary_foreground)
                                                                        .font_semibold()
                                                                        .hover(|s| s.bg(cx.theme().accent).text_color(cx.theme().accent_foreground))
                                                                        .on_mouse_down(MouseButton::Left, {
                                                                            let a = a_new.clone();
                                                                            let p_name = pm_name_inp.clone();
                                                                            let p_w = pm_w_inp.clone();
                                                                            let p_h = pm_h_inp.clone();
                                                                            let p_fps = pm_fps_inp.clone();
                                                                            let p_dur = pm_dur_inp.clone();
                                                                            move |_event, _window, cx| {
                                                                                let name = p_name.read(cx).value().trim().to_string();
                                                                                let w_val: u32 = p_w.read(cx).value().trim().parse().unwrap_or(1920);
                                                                                let h_val: u32 = p_h.read(cx).value().trim().parse().unwrap_or(1080);
                                                                                let fps_val: f64 = p_fps.read(cx).value().trim().parse().unwrap_or(30.0);
                                                                                let dur_val: f64 = p_dur.read(cx).value().trim().parse().unwrap_or(10.0);
                                                                                s_new_custom.update(cx, |s, cx| {
                                                                                    let name_str = if name.trim().is_empty() {
                                                                                        let num = s.project.compositions.len() + 1;
                                                                                        format!("Comp {num}")
                                                                                    } else {
                                                                                        name
                                                                                    };
                                                                                    let _ = s.create_composition(&name_str, w_val, h_val, fps_val, dur_val);
                                                                                    cx.notify();
                                                                                });
                                                                                a.update(cx, |_this, cx| cx.notify());
                                                                            }
                                                                        })
                                                                        .child("+ Create")
                                                                )
                                                        )
                                                )
                                        )
                                        .child({
                                            let s_res1 = self.state.clone();
                                            let s_res2 = self.state.clone();
                                            let s_fps1 = self.state.clone();
                                            let s_fps2 = self.state.clone();
                                            let s_dur1 = self.state.clone();
                                            let s_dur2 = self.state.clone();
                                            let s_apply_cust = self.state.clone();
                                            let a_upd = cx.entity().clone();

                                            let (cur_w, cur_h, cur_fps, cur_dur) = active_comp.as_ref().map(|c| (c.width, c.height, c.frame_rate, c.duration.seconds())).unwrap_or((1920, 1080, 30.0, 5.0));

                                            let act_w_clone = pm_act_w_inp.clone();
                                            let act_h_clone = pm_act_h_inp.clone();
                                            let act_fps_clone = pm_act_fps_inp.clone();
                                            let act_dur_clone = pm_act_dur_inp.clone();

                                            v_flex()
                                                .gap_2()
                                                .p_2p5()
                                                .rounded_md()
                                                .bg(cx.theme().secondary)
                                                .border_1()
                                                .border_color(cx.theme().border)
                                                .child(div().text_xs().font_semibold().text_color(cx.theme().foreground).child("Active Composition Settings"))
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .text_xs()
                                                        .child(div().text_color(cx.theme().muted_foreground).child("Quick Resolution"))
                                                        .child(
                                                            h_flex()
                                                                .gap_1()
                                                                .child(
                                                                    div()
                                                                        .id("pm_preset_1080p")
                                                                        .test_support()
                                                                        .cursor_pointer()
                                                                        .px_2()
                                                                        .py_0p5()
                                                                        .rounded_sm()
                                                                        .bg(if cur_w == 1920 && cur_h == 1080 { cx.theme().primary } else { cx.theme().muted })
                                                                        .text_color(if cur_w == 1920 && cur_h == 1080 { cx.theme().primary_foreground } else { cx.theme().foreground })
                                                                        .child("1920×1080")
                                                                        .on_mouse_down(MouseButton::Left, {
                                                                            let a = a_upd.clone();
                                                                            move |_event, _window, cx| {
                                                                                s_res1.update(cx, |s, cx| {
                                                                                    s.update_project_settings("", 1920, 1080, cur_fps, cur_dur);
                                                                                    cx.notify();
                                                                                });
                                                                                a.update(cx, |_this, cx| cx.notify());
                                                                            }
                                                                        })
                                                                )
                                                                .child(
                                                                    div()
                                                                        .id("pm_preset_4k")
                                                                        .test_support()
                                                                        .cursor_pointer()
                                                                        .px_2()
                                                                        .py_0p5()
                                                                        .rounded_sm()
                                                                        .bg(if cur_w == 3840 && cur_h == 2160 { cx.theme().primary } else { cx.theme().muted })
                                                                        .text_color(if cur_w == 3840 && cur_h == 2160 { cx.theme().primary_foreground } else { cx.theme().foreground })
                                                                        .child("3840×2160")
                                                                        .on_mouse_down(MouseButton::Left, {
                                                                            let a = a_upd.clone();
                                                                            move |_event, _window, cx| {
                                                                                s_res2.update(cx, |s, cx| {
                                                                                    s.update_project_settings("", 3840, 2160, cur_fps, cur_dur);
                                                                                    cx.notify();
                                                                                });
                                                                                a.update(cx, |_this, cx| cx.notify());
                                                                            }
                                                                        })
                                                                )
                                                        )
                                                )
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .text_xs()
                                                        .child(div().text_color(cx.theme().muted_foreground).child("Quick Frame Rate"))
                                                        .child(
                                                            h_flex()
                                                                .gap_1()
                                                                .child(
                                                                    div()
                                                                        .id("pm_fps_30")
                                                                        .test_support()
                                                                        .cursor_pointer()
                                                                        .px_2()
                                                                        .py_0p5()
                                                                        .rounded_sm()
                                                                        .bg(if (cur_fps - 30.0).abs() < 0.1 { cx.theme().primary } else { cx.theme().muted })
                                                                        .text_color(if (cur_fps - 30.0).abs() < 0.1 { cx.theme().primary_foreground } else { cx.theme().foreground })
                                                                        .child("30 fps")
                                                                        .on_mouse_down(MouseButton::Left, {
                                                                            let a = a_upd.clone();
                                                                            move |_event, _window, cx| {
                                                                                s_fps1.update(cx, |s, cx| {
                                                                                    s.update_project_settings("", cur_w, cur_h, 30.0, cur_dur);
                                                                                    cx.notify();
                                                                                });
                                                                                a.update(cx, |_this, cx| cx.notify());
                                                                            }
                                                                        })
                                                                )
                                                                .child(
                                                                    div()
                                                                        .id("pm_fps_60")
                                                                        .test_support()
                                                                        .cursor_pointer()
                                                                        .px_2()
                                                                        .py_0p5()
                                                                        .rounded_sm()
                                                                        .bg(if (cur_fps - 60.0).abs() < 0.1 { cx.theme().primary } else { cx.theme().muted })
                                                                        .text_color(if (cur_fps - 60.0).abs() < 0.1 { cx.theme().primary_foreground } else { cx.theme().foreground })
                                                                        .child("60 fps")
                                                                        .on_mouse_down(MouseButton::Left, {
                                                                            let a = a_upd.clone();
                                                                            move |_event, _window, cx| {
                                                                                s_fps2.update(cx, |s, cx| {
                                                                                    s.update_project_settings("", cur_w, cur_h, 60.0, cur_dur);
                                                                                    cx.notify();
                                                                                });
                                                                                a.update(cx, |_this, cx| cx.notify());
                                                                            }
                                                                        })
                                                                )
                                                        )
                                                )
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .text_xs()
                                                        .child(div().text_color(cx.theme().muted_foreground).child("Quick Duration"))
                                                        .child(
                                                            h_flex()
                                                                .gap_1()
                                                                .child(
                                                                    div()
                                                                        .id("pm_dur_5s")
                                                                        .test_support()
                                                                        .cursor_pointer()
                                                                        .px_2()
                                                                        .py_0p5()
                                                                        .rounded_sm()
                                                                        .bg(if (cur_dur - 5.0).abs() < 0.1 { cx.theme().primary } else { cx.theme().muted })
                                                                        .text_color(if (cur_dur - 5.0).abs() < 0.1 { cx.theme().primary_foreground } else { cx.theme().foreground })
                                                                        .child("5.0s")
                                                                        .on_mouse_down(MouseButton::Left, {
                                                                            let a = a_upd.clone();
                                                                            move |_event, _window, cx| {
                                                                                s_dur1.update(cx, |s, cx| {
                                                                                    s.update_project_settings("", cur_w, cur_h, cur_fps, 5.0);
                                                                                    cx.notify();
                                                                                });
                                                                                a.update(cx, |_this, cx| cx.notify());
                                                                            }
                                                                        })
                                                                )
                                                                .child(
                                                                    div()
                                                                        .id("pm_dur_10s")
                                                                        .test_support()
                                                                        .cursor_pointer()
                                                                        .px_2()
                                                                        .py_0p5()
                                                                        .rounded_sm()
                                                                        .bg(if (cur_dur - 10.0).abs() < 0.1 { cx.theme().primary } else { cx.theme().muted })
                                                                        .text_color(if (cur_dur - 10.0).abs() < 0.1 { cx.theme().primary_foreground } else { cx.theme().foreground })
                                                                        .child("10.0s")
                                                                        .on_mouse_down(MouseButton::Left, {
                                                                            let a = a_upd.clone();
                                                                            move |_event, _window, cx| {
                                                                                s_dur2.update(cx, |s, cx| {
                                                                                    s.update_project_settings("", cur_w, cur_h, cur_fps, 10.0);
                                                                                    cx.notify();
                                                                                });
                                                                                a.update(cx, |_this, cx| cx.notify());
                                                                            }
                                                                        })
                                                                )
                                                        )
                                                )
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .text_xs()
                                                        .pt_1()
                                                        .border_t_1()
                                                        .border_color(cx.theme().border)
                                                        .child(
                                                            h_flex()
                                                                .gap_1p5()
                                                                .items_center()
                                                                .child(div().text_color(cx.theme().muted_foreground).child("Custom:"))
                                                                .child(Input::new(&act_w_clone).id("pm_act_w_input").w(px(55.)))
                                                                .child(div().text_color(cx.theme().muted_foreground).child("×"))
                                                                .child(Input::new(&act_h_clone).id("pm_act_h_input").w(px(55.)))
                                                                .child(div().text_color(cx.theme().muted_foreground).child("fps:"))
                                                                .child(Input::new(&act_fps_clone).id("pm_act_fps_input").w(px(45.)))
                                                                .child(div().text_color(cx.theme().muted_foreground).child("dur:"))
                                                                .child(Input::new(&act_dur_clone).id("pm_act_dur_input").w(px(45.)))
                                                        )
                                                        .child(
                                                            div()
                                                                .id("pm_apply_custom_settings")
                                                                .test_support()
                                                                .cursor_pointer()
                                                                .px_2()
                                                                .py_1()
                                                                .rounded_sm()
                                                                .bg(cx.theme().primary)
                                                                .text_color(cx.theme().primary_foreground)
                                                                .font_semibold()
                                                                .hover(|s| s.bg(cx.theme().accent).text_color(cx.theme().accent_foreground))
                                                                .on_mouse_down(MouseButton::Left, {
                                                                    let a = a_upd.clone();
                                                                    let w_in = act_w_clone.clone();
                                                                    let h_in = act_h_clone.clone();
                                                                    let fps_in = act_fps_clone.clone();
                                                                    let dur_in = act_dur_clone.clone();
                                                                    move |_event, _window, cx| {
                                                                        let w_val: u32 = w_in.read(cx).value().trim().parse().unwrap_or(cur_w);
                                                                        let h_val: u32 = h_in.read(cx).value().trim().parse().unwrap_or(cur_h);
                                                                        let fps_val: f64 = fps_in.read(cx).value().trim().parse().unwrap_or(cur_fps);
                                                                        let dur_val: f64 = dur_in.read(cx).value().trim().parse().unwrap_or(cur_dur);
                                                                        s_apply_cust.update(cx, |s, cx| {
                                                                            s.update_project_settings("", w_val, h_val, fps_val, dur_val);
                                                                            cx.notify();
                                                                        });
                                                                        a.update(cx, |_this, cx| cx.notify());
                                                                    }
                                                                })
                                                                .child("Apply")
                                                        )
                                                )
                                        })
                                        .child(
                                            h_flex()
                                                .justify_end()
                                                .child(
                                                    div()
                                                        .id("pm_done_button")
                                                        .test_support()
                                                        .cursor_pointer()
                                                        .px_4()
                                                        .py_1p5()
                                                        .rounded_sm()
                                                        .bg(cx.theme().primary)
                                                        .text_color(cx.theme().primary_foreground)
                                                        .text_xs()
                                                        .font_semibold()
                                                        .hover(|s| s.bg(cx.theme().accent).text_color(cx.theme().accent_foreground))
                                                        .on_mouse_down(MouseButton::Left, {
                                                            let a = cx.entity().clone();
                                                            move |_event, _window, cx| {
                                                                a.update(cx, |this, cx| {
                                                                    this.show_project_manager = false;
                                                                    cx.notify();
                                                                });
                                                            }
                                                        })
                                                        .child("Done")
                                                )
                                        )
                                )
                        )
                )
                .into_any_element(),
            );
        }
        if self.show_export {
            let dlg_w = 440.0f32;
            let dlg_h = 330.0f32;
            let dlg_pos = point(
                px((vw_f - dlg_w).max(8.0) / 2.0),
                px((vh_f - dlg_h).max(8.0) / 2.0),
            );
            let a_close = cx.entity().clone();
            let a_fmt = cx.entity().clone();
            let a_go = cx.entity().clone();
            let s_go = self.state.clone();
            let formats = export::ExportFormat::all();
            let cur_fmt = self.export_format_idx.min(formats.len().saturating_sub(1));
            let cur_format = formats[cur_fmt];
            let comp = self.state.read(cx).active_composition().cloned();
            let comp_meta = match &comp {
                Some(c) => format!(
                    "{} · {}×{} · {:.2} fps · {} frames ({:.2}s)",
                    c.name,
                    c.width,
                    c.height,
                    c.frame_rate,
                    c.duration.frames(),
                    c.duration.seconds()
                ),
                None => "No composition open".to_string(),
            };
            let ffmpeg_ok = export::find_ffmpeg().is_some();
            // Format tiles laid out 3 + 2; one test id per format
            // (`export_format_0` … `export_format_4`).
            let mut tile_grid = v_flex().gap_1().w_full();
            for row in 0..2 {
                let mut line = h_flex().gap_1().w_full();
                for col in 0..3 {
                    let i = row * 3 + col;
                    if i >= formats.len() {
                        line = line.child(div().flex_1());
                        continue;
                    }
                    let f = formats[i];
                    let is_cur = i == cur_fmt;
                    let a_pick = a_fmt.clone();
                    line = line.child(
                        div()
                            .id(SharedString::from(format!("export_format_{i}")))
                            .test_support()
                            .flex_1()
                            .cursor_pointer()
                            .px_2()
                            .py_1p5()
                            .rounded_sm()
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(if is_cur {
                                cx.theme().primary
                            } else {
                                cx.theme().secondary
                            })
                            .text_color(if is_cur {
                                cx.theme().primary_foreground
                            } else {
                                cx.theme().foreground
                            })
                            .text_xs()
                            .child(f.label())
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                a_pick.update(cx, |this, cx| {
                                    if !this.export_busy {
                                        this.export_format_idx = i;
                                        cx.notify();
                                    }
                                });
                            }),
                    );
                }
                tile_grid = tile_grid.child(line);
            }
            let progress_line = match self.export_progress {
                Some((done, total)) => {
                    let pct = if total > 0 {
                        (done as f32 / total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    v_flex()
                        .gap_1()
                        .w_full()
                        .child(
                            div()
                                .id("export_progress_label")
                                .test_support()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("Rendering… {done}/{total} frames")),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(6.))
                                .rounded_sm()
                                .bg(cx.theme().secondary)
                                .child(
                                    div()
                                        .h_full()
                                        .rounded_sm()
                                        .bg(cx.theme().primary)
                                        .w(px((dlg_w - 32.0) * pct)),
                                ),
                        )
                        .into_any_element()
                }
                None => div().into_any_element(),
            };
            let render_label = if self.export_busy {
                "Rendering…"
            } else {
                "Render"
            };
            let render_enabled = comp.is_some() && !self.export_busy;
            let a_go2 = a_go.clone();
            let s_go2 = s_go.clone();
            dialogs.push(
                deferred(
                    Positioner::corner(Anchor::TopLeft, dlg_pos)
                        .margin(px(8.))
                        .occlude()
                        .child(
                            div()
                                .id("export_dialog")
                                .test_support()
                                .w(px(dlg_w))
                                .bg(cx.theme().background)
                                .border_1()
                                .border_color(cx.theme().border)
                                .rounded_md()
                                .shadow_lg()
                                .p_4()
                                .child(
                                    v_flex()
                                        .gap_3()
                                        .child(
                                            v_flex()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .font_bold()
                                                        .text_sm()
                                                        .child("Export Composition"),
                                                )
                                                .child(
                                                    div()
                                                        .id("export_comp_meta")
                                                        .test_support()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(comp_meta),
                                                ),
                                        )
                                        .child(tile_grid)
                                        .child(
                                            div()
                                                .id("export_format_hint")
                                                .test_support()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(cur_format.hint()),
                                        )
                                        .child(if cur_format.is_movie() && !ffmpeg_ok {
                                            div()
                                                .id("export_ffmpeg_warning")
                                                .test_support()
                                                .text_xs()
                                                .text_color(cx.theme().warning)
                                                .child(
                                                    "ffmpeg was not found, so frames will be written as a PNG sequence instead.",
                                                )
                                                .into_any_element()
                                        } else {
                                            div().into_any_element()
                                        })
                                        .child(progress_line)
                                        .child(
                                            h_flex()
                                                .gap_2()
                                                .justify_end()
                                                .w_full()
                                                .child(
                                                    div()
                                                        .id("export_cancel_btn")
                                                        .test_support()
                                                        .cursor_pointer()
                                                        .px_3()
                                                        .py_1()
                                                        .rounded_sm()
                                                        .border_1()
                                                        .border_color(cx.theme().border)
                                                        .text_xs()
                                                        .text_color(cx.theme().foreground)
                                                        .hover(|s| s.bg(cx.theme().secondary))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            move |_event, _window, cx| {
                                                                a_close.update(cx, |this, cx| {
                                                                    this.show_export = false;
                                                                    cx.notify();
                                                                });
                                                            },
                                                        )
                                                        .child("Cancel"),
                                                )
                                                .child(
                                                    div()
                                                        .id("export_render_btn")
                                                        .test_support()
                                                        .cursor_pointer()
                                                        .px_3()
                                                        .py_1()
                                                        .rounded_sm()
                                                        .bg(if render_enabled {
                                                            cx.theme().primary
                                                        } else {
                                                            cx.theme().muted
                                                        })
                                                        .text_color(if render_enabled {
                                                            cx.theme().primary_foreground
                                                        } else {
                                                            cx.theme().muted_foreground
                                                        })
                                                        .text_xs()
                                                        .font_semibold()
                                                        .child(render_label)
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            move |_event, _window, cx| {
                                                                if a_go2.read(cx).export_busy {
                                                                    return;
                                                                }
                                                                let (a, s) =
                                                                    (a_go2.clone(), s_go2.clone());
                                                                request_export_run(&a, &s, cx);
                                                            },
                                                        ),
                                                ),
                                        )
                                ),
                        ),
                )
                .into_any_element(),
            );
        }
        if let Some(toast_text) = self.state.read(cx).property_link_toast.clone() {
            let s_dismiss = self.state.clone();
            let toast_pos = point(px((vw_f - 380.0).max(8.0) / 2.0), px(vh_f - 60.0));
            dialogs.push(
                deferred(
                    Positioner::corner(Anchor::TopLeft, toast_pos)
                        .margin(px(8.))
                        .occlude()
                        .child(
                            h_flex()
                                .id("property_link_toast")
                                .test_support()
                                .items_center()
                                .gap_2()
                                .px_3()
                                .py_1p5()
                                .rounded_full()
                                .bg(panels::ae::pewter())
                                .border_1()
                                .border_color(panels::ae::haze())
                                .shadow_lg()
                                .child(
                                    div()
                                        .w(px(14.))
                                        .h(px(14.))
                                        .items_center()
                                        .justify_center()
                                        .text_color(panels::ae::ash())
                                        .child(gpui_kit::assets::IconName::Link),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .text_color(panels::ae::paper())
                                        .child(toast_text),
                                )
                                .child(
                                    div()
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(panels::ae::smoke())
                                        .hover(|s| s.text_color(panels::ae::white()))
                                        .child("✕")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            move |_event, _window, cx| {
                                                s_dismiss.update(cx, |s, cx| {
                                                    s.property_link_toast = None;
                                                    cx.notify();
                                                });
                                            },
                                        ),
                                ),
                        ),
                )
                .into_any_element(),
            );
        }
        let main_workspace = v_flex()
            .flex_1()
            .size_full()
            .overflow_hidden()
            .child(div().flex_1().size_full().child(self.dock_area.clone()))
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                // Clicking the workspace dismisses open menus.
                close_key.update(cx, |this, cx| {
                    if this.open_menu.take().is_some() {
                        cx.notify();
                    }
                });
            })
            .into_any_element();

        div()
            .id("app_view")
            .track_focus(&self.focus_handle)
            .test_support()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            // OS drag-and-drop: files dropped anywhere land in the Project
            // bin and import into the active composition.
            .on_drop({
                let state = self.state.clone();
                let app = cx.entity().clone();
                move |paths: &ExternalPaths, _window, cx| {
                    let files: Vec<std::path::PathBuf> = paths.paths().to_vec();
                    if files.is_empty() {
                        return;
                    }
                    let note = state.update(cx, |s, cx| {
                        let note = match s.import_multiple_media_files(&files) {
                            Ok(count) => format!("Imported {count} files"),
                            Err(e) => format!("Import error: {e}"),
                        };
                        cx.notify();
                        note
                    });
                    app.update(cx, |a, cx| {
                        a.menu_note = Some(note);
                        cx.notify();
                    });
                }
            })
            .on_action({
                let state = self.state.clone();
                move |_: &TogglePlayback, window, cx| {
                    // Typing in any text input (layer text, font/size
                    // fields, scrub editors) must not toggle playback.
                    if window.has_focused_input(cx) {
                        return;
                    }
                    state.update(cx, |s, cx| {
                        s.toggle_playback();
                        cx.notify();
                    });
                }
            })
            .on_action({
                let state = self.state.clone();
                move |_: &SelectMoveTool, _window, cx| {
                    state.update(cx, |s, cx| {
                        s.set_tool(state::EditorTool::Move);
                        cx.notify();
                    });
                }
            })
            .on_action({
                let state = self.state.clone();
                move |_: &SelectHandTool, _window, cx| {
                    state.update(cx, |s, cx| {
                        s.set_tool(state::EditorTool::Hand);
                        cx.notify();
                    });
                }
            })
            .on_action({
                let state = self.state.clone();
                move |_: &SelectRotateTool, _window, cx| {
                    state.update(cx, |s, cx| {
                        s.set_tool(state::EditorTool::Rotate);
                        cx.notify();
                    });
                }
            })
            .on_action({
                let state = self.state.clone();
                move |_: &SelectPenTool, _window, cx| {
                    state.update(cx, |s, cx| {
                        s.set_tool(state::EditorTool::Pen);
                        cx.notify();
                    });
                }
            })
            .on_action({
                let state = self.state.clone();
                move |_: &SelectTextTool, _window, cx| {
                    state.update(cx, |s, cx| {
                        s.set_tool(state::EditorTool::Text);
                        cx.notify();
                    });
                }
            })
            .on_action({
                let state = self.state.clone();
                move |_: &CycleShapeTool, _window, cx| {
                    state.update(cx, |s, cx| {
                        s.cycle_shape_tool();
                        cx.notify();
                    });
                }
            })
            .on_action({
                let panels = self.panels.clone();
                let state = self.state.clone();
                move |_: &FitGraphView, _window, cx| {
                    if !state.read(cx).spline_editor_open {
                        return;
                    }
                    panels.timeline.update(cx, |this, cx| {
                        this.reset_graph_view();
                        cx.notify();
                    });
                }
            })
            .on_key_down(move |event, window, cx| {
                // Space with a focused text input types a space; it must
                // not reach the playback toggle below.
                let typing_in_input = window.has_focused_input(cx);
                let mods = event.keystroke.modifiers;
                let ctrl = mods.control || mods.platform;
                let key = event.keystroke.key.to_lowercase();
                // Global menu shortcuts (modifier-guarded so typing is safe).
                if ctrl && key == "z" && !mods.shift {
                    state_key.update(cx, |s, cx| {
                        s.undo();
                        cx.notify();
                    });
                    return;
                } else if (ctrl && key == "y") || (ctrl && key == "z" && mods.shift) {
                    state_key.update(cx, |s, cx| {
                        s.redo();
                        cx.notify();
                    });
                    return;
                } else if ctrl && key == "n" {
                    let (a, s) = (app_key.clone(), state_key.clone());
                    request_new_project(&a, &s, cx);
                    return;
                } else if ctrl && key == "k" {
                    app_key.update(cx, |this, cx| {
                        this.open_menu = None;
                        this.show_project_manager = true;
                        cx.notify();
                    });
                    return;
                } else if ctrl && key == "m" {
                    app_key.update(cx, |this, cx| {
                        this.open_menu = None;
                        this.show_export = true;
                        this.export_progress = None;
                        cx.notify();
                    });
                    return;
                } else if ctrl && key == "s" && mods.shift {
                    let (a, s) = (app_key.clone(), state_key.clone());
                    request_save_project_as(&a, &s, cx);
                    return;
                } else if ctrl && key == "s" && !mods.shift {
                    let (a, s) = (app_key.clone(), state_key.clone());
                    request_save_project(&a, &s, cx);
                    return;
                } else if ctrl && key == "o" {
                    let (a, s) = (app_key.clone(), state_key.clone());
                    request_open_project(&a, &s, cx);
                    return;
                } else if ctrl && key == "i" {
                    let (a, s) = (app_key.clone(), state_key.clone());
                    request_import_file(&a, &s, cx);
                    return;
                } else if ctrl && key == "q" {
                    request_quit();
                } else if ctrl && key == "d" {
                    state_key.update(cx, |s, cx| {
                        if let Some(id) = s.selected_layer_id.clone() {
                            let _ = s.duplicate_layer(&id);
                        }
                        cx.notify();
                    });
                    return;
                } else if key == "escape" {
                    app_key.update(cx, |this, cx| {
                        this.open_menu = None;
                        this.show_about = false;
                        this.show_new_project = false;
                        this.show_project_manager = false;
                        this.show_settings = false;
                        this.show_export = false;
                        cx.notify();
                    });
                    state_key.update(cx, |s, cx| {
                        s.tool_flyout = false;
                        // Esc also exits mask node-edit mode.
                        s.set_active_mask_edit(None);
                        cx.notify();
                    });
                    // Esc clears the spline/timeline key selection.
                    let panels = app_key.read(cx).panels().clone();
                    panels.timeline.update(cx, |tl, cx| {
                        if !tl.graph_sel_keys.is_empty() {
                            tl.graph_sel_keys.clear();
                            cx.notify();
                        }
                    });
                    return;
                }
                if key == "space" || key == " " {
                    if !typing_in_input {
                        state_key.update(cx, |s, cx| {
                            s.toggle_playback();
                            cx.notify();
                        });
                    }
                } else if key == "delete" || key == "backspace" {
                    if !typing_in_input {
                        // Spline marquee selection deletes keys first (AE).
                        let sel_keys = {
                            let panels = app_key.read(cx).panels().clone();
                            panels.timeline.read(cx).graph_sel_keys.clone()
                        };
                        let spline_open = state_key.read(cx).spline_editor_open;
                        if spline_open && !sel_keys.is_empty() {
                            state_key.update(cx, |s, cx| {
                                s.remove_graph_keys(&sel_keys);
                                cx.notify();
                            });
                            let panels = app_key.read(cx).panels().clone();
                            panels.timeline.update(cx, |tl, cx| {
                                tl.graph_sel_keys.clear();
                                cx.notify();
                            });
                        } else {
                            state_key.update(cx, |s, cx| {
                                if let Some((lid, mid)) = s.active_mask_edit.take() {
                                    let _ = s.remove_layer_mask(&lid, &mid);
                                } else {
                                    let _ = s.delete_selected_layer();
                                }
                                cx.notify();
                            });
                        }
                    }
                } else if key == "home" {
                    state_key.update(cx, |s, cx| {
                        s.jump_to_start();
                        cx.notify();
                    });
                } else if key == "end" {
                    state_key.update(cx, |s, cx| {
                        s.jump_to_end();
                        cx.notify();
                    });
                } else if key == "left" || key == "arrowleft" {
                    state_key.update(cx, |s, cx| {
                        s.step_backward();
                        cx.notify();
                    });
                } else if key == "right" || key == "arrowright" {
                    state_key.update(cx, |s, cx| {
                        s.step_forward();
                        cx.notify();
                    });
                } else if key == "[" {
                    state_key.update(cx, |s, cx| {
                        let _ = s.trim_selected_layer_in_to_playhead();
                        cx.notify();
                    });
                } else if key == "f" {
                    // Fit View in the Graph Editor (no-op elsewhere).
                    if state_key.read(cx).spline_editor_open {
                        let panels = app_key.read(cx).panels().clone();
                        panels.timeline.update(cx, |this, cx| {
                            this.reset_graph_view();
                            cx.notify();
                        });
                    }
                } else if key == "]" {
                    state_key.update(cx, |s, cx| {
                        let _ = s.trim_selected_layer_out_to_playhead();
                        cx.notify();
                    });
                } else if !ctrl && !mods.alt && state_key.read(cx).value_editor.is_none() {
                    if key == "v" {
                        state_key.update(cx, |s, cx| {
                            s.select_tool(EditorTool::Move);
                            cx.notify();
                        });
                    } else if key == "g" {
                        state_key.update(cx, |s, cx| {
                            s.select_tool(EditorTool::Pen);
                            cx.notify();
                        });
                    } else if key == "q" {
                        state_key.update(cx, |s, cx| {
                            s.cycle_shape_tool();
                            cx.notify();
                        });
                    } else if key == "m" {
                        let panels = app_key.read(cx).panels().clone();
                        state_key.update(cx, |s, cx| {
                            let (rev, _is_all) = s.handle_m_shortcut();
                            if let Some(lid) = s.selected_layer_id.clone() {
                                panels.timeline.update(cx, |tl, cx| {
                                    tl.set_layer_expanded(&lid, rev);
                                    cx.notify();
                                });
                            }
                            cx.notify();
                        });
                    }
                }
            })
            .child(menubar)
            .child(toolbar)
            .child(main_workspace)
            .children(dialogs)
    }
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if args
        .iter()
        .any(|a| a == "--render-preview" || a == "--export-demo-frame")
    {
        let out_path = args
            .get(2)
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("docs/images/composition_preview.png"));
        if let Some(parent) = out_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let state = EditorState::new();
        state
            .export_frame_as_png(&out_path)
            .expect("export frame as png");
        println!("Exported composition preview to {}", out_path.display());
        return;
    }

    let app = gpui_kit::application().with_assets(gpui_kit::assets::AllAssets);
    app.run(|cx| {
        gpui_kit::init(cx);
        let boot_settings = crate::state::load_settings();
        let boot_theme = boot_settings.theme_mode();
        crate::state::set_accent_index(boot_settings.accent_idx());
        Theme::change(boot_theme, None, cx);
        apply_stitch_theme(cx);

        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |window, cx| {
                window.activate_window();
                window.set_window_title("Motion Compositor");
                Theme::change(boot_theme, Some(window), cx);
                apply_stitch_theme(cx);
                let state = cx.new(|_| EditorState::blank());
                let view = cx.new(|cx| AppView::new_with_state(state, window, cx));
                view.update(cx, |view, cx| view.load_persisted_settings(cx));
                cx.new(|cx| Root::new(view, window, cx).bg(cx.theme().background))
            },
        )
        .expect("failed to open window");
        cx.activate(true);
    });
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
