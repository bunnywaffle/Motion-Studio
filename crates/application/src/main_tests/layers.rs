// Split from main_tests.rs (shared helpers + uses stay in the parent).
use super::*;
use crate::state::EditorState;
use crate::AppView;
use gpui_kit::component::{Root, Theme, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{px, size, Entity, SharedString, TestAppContext};

#[gpui_kit::test]
fn test_layer_selection_and_inspector_sync(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    // Initially accent layer selected
    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        assert_eq!(state.selected_layer_id, Some("layer_accent".to_string()));
        let layer = state.selected_layer().unwrap();
        assert_eq!(layer.name, "Animated Box");
    });

    // Switch selection to badge layer
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_badge".to_string()));
            cx.notify();
        });
    });

    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        assert_eq!(state.selected_layer_id, Some("layer_badge".to_string()));
        let layer = state.selected_layer().unwrap();
        assert_eq!(layer.name, "Accent Badge");
    });

    // Clear selection
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(None);
            cx.notify();
        });
    });

    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        assert_eq!(state.selected_layer_id, None);
        assert!(state.selected_layer().is_none());
    });
}

#[gpui_kit::test]
fn test_adding_new_solid_layer(cx: &mut TestAppContext) {
    use project::Color;

    cx.update(gpui_kit::init);
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    let new_layer_id = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            let id = s
                .add_solid_layer(
                    "Golden Solid",
                    Color::from_rgba_u8(245, 158, 11, 255),
                    500,
                    300,
                )
                .expect("added solid");
            cx.notify();
            id
        })
    });

    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let comp = state.active_composition().unwrap();
        assert_eq!(comp.layers.len(), 4);
        assert_eq!(state.selected_layer_id, Some(new_layer_id.clone()));

        let eval = state.evaluate_current_frame().unwrap();
        assert!(eval.get_layer(&new_layer_id).is_some());
        assert!(eval.render_layers().iter().any(|l| l.id == new_layer_id));
    });
}

#[gpui_kit::test]
fn test_space_in_focused_text_input_does_not_toggle_playback(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            let id = s.add_text_layer("Hi", None).unwrap();
            s.select_layer(Some(id.clone()));
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Focus the inspector text field: playback toggles (both the
        // action and the key fallback) must stand down while typing.
        window.click(SharedString::from("text_content_input"), cx);
        window.render_frame(cx);
        window.dispatch_action(crate::TogglePlayback.boxed_clone(), cx);
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("space").unwrap(), cx);
    })
    .expect("update_window failed");

    cx.run_until_parked();
    assert!(!app_view.read_with(cx, |view, cx| view.state().read(cx).is_playing));

    // Unfocused, the same inputs toggle playback as before.
    cx.update_window(handle.into(), |_, window, cx| {
        let focus_handle = app_view.read(cx).focus_handle().clone();
        window.focus(&focus_handle, cx);
        window.render_frame(cx);
        window.dispatch_action(crate::TogglePlayback.boxed_clone(), cx);
    })
    .expect("update_window failed");

    cx.run_until_parked();
    assert!(app_view.read_with(cx, |view, cx| view.state().read(cx).is_playing));
}

#[gpui_kit::test]
fn test_properties_panel_layer_type_and_opacity_evaluation(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    // 1. Initial selection is accent solid (100% opacity at frame 0)
    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let layer = state.selected_layer().unwrap();
        let tc = state.clock.timecode();
        let op = layer.opacity.evaluate_at(&tc).clamp(0.0, 100.0);
        assert_eq!(
            op, 100.0,
            "Opacity must evaluate to 100% (not normalized 1.0)"
        );
    });

    // 2. Select badge layer with animated opacity fade-in
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_badge".to_string()));
            // Jump to frame 30 (mid-fade: 15->45)
            s.seek_frame(30);
            cx.notify();
        });
    });

    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let layer = state.selected_layer().unwrap();
        let tc = state.clock.timecode();
        let op = layer.opacity.evaluate_at(&tc).clamp(0.0, 100.0);
        assert!(
            (op - 50.0).abs() < 1e-3,
            "At frame 30, badge opacity should be 50%"
        );
    });

    // 3. Jump to frame 45 (end of fade)
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.seek_frame(45);
            cx.notify();
        });
    });

    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let layer = state.selected_layer().unwrap();
        let tc = state.clock.timecode();
        let op = layer.opacity.evaluate_at(&tc).clamp(0.0, 100.0);
        assert_eq!(op, 100.0, "At frame 45, badge opacity should reach 100%");
    });

    // 4. Nudge opacity down by -20% and toggle visibility off
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.nudge_opacity(-20.0);
            s.toggle_selected_layer_visibility();
            cx.notify();
        });
    });

    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let layer = state.selected_layer().unwrap();
        assert!(!layer.visible);
        let tc = state.clock.timecode();
        let op = layer.opacity.evaluate_at(&tc).clamp(0.0, 100.0);
        assert_eq!(
            op, 80.0,
            "Layer opacity property should remain 80% even when visibility is toggled off"
        );
    });
}

#[test]
fn test_media_import_and_layer_creation() {
    use crate::state::EditorState;
    use project::LayerSource;

    let temp_dir = std::env::temp_dir();
    let test_img_path = temp_dir.join("motion_studio_test_import.png");
    let img = image::RgbaImage::new(320, 240);
    img.save(&test_img_path)
        .expect("failed to create test image");

    let mut state = EditorState::new();
    let layer_id = state
        .import_media_file(test_img_path.clone())
        .expect("import_media_file failed");

    // Verify layer selection
    assert_eq!(state.selected_layer_id.as_deref(), Some(layer_id.as_str()));

    // Verify asset registered
    assert!(state.project.assets.iter().any(|a| a.path == test_img_path));

    // Verify layer properties in active composition
    let comp = state.active_composition().expect("active comp");
    let layer = comp.get_layer(&layer_id).expect("media layer found");

    match &layer.source {
        LayerSource::Image { asset_id } => {
            assert!(!asset_id.is_empty());
        }
        other => panic!("Expected Image layer source, got {other:?}"),
    }

    // Layer should be centered in composition: (0, 0)
    assert_eq!(layer.transform.position.value.x, 0.0);
    assert_eq!(layer.transform.position.value.y, 0.0);
    // Anchor point centered on image dimensions 320x240
    assert_eq!(layer.transform.anchor_point.value.x, 160.0);
    assert_eq!(layer.transform.anchor_point.value.y, 120.0);

    let _ = std::fs::remove_file(test_img_path);
}

fn write_test_wav(path: &std::path::Path, seconds: f32) {
    let rate = 8000u32;
    let n = (rate as f32 * seconds) as usize;
    let data_len = (n * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..n {
        let s = ((i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 12000.0) as i16;
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(path, bytes).expect("write test wav");
}

#[test]
fn test_audio_import_creates_audio_layer_and_waveform() {
    use crate::state::EditorState;
    use project::LayerSource;

    let wav = std::env::temp_dir().join("motion_studio_test_audio_import.wav");
    write_test_wav(&wav, 0.5);
    let mut state = EditorState::new();
    let layer_id = state
        .import_media_file(wav.clone())
        .expect("import audio wav");
    let comp = state.active_composition().expect("active comp");
    let layer = comp.get_layer(&layer_id).expect("audio layer");
    assert!(
        matches!(&layer.source, LayerSource::Audio { asset_id } if !asset_id.is_empty()),
        "expected Audio layer, got {:?}",
        layer.source
    );
    assert_eq!(layer.name, "motion_studio_test_audio_import");
    // Audio layers carry no pixels, so they stay out of the render list.
    let evaluator = compositor::LayerStackEvaluator::new();
    let stack = evaluator
        .evaluate_composition(&state.project, &comp.id, &state.clock.timecode())
        .expect("evaluate comp");
    assert!(!stack.render_list.contains(&layer_id));
    // Missing ffmpeg yields zeroed buckets, never a panic.
    let peaks = crate::audio::waveform_peaks(&wav, 16);
    assert_eq!(peaks.len(), 16);
    assert!(peaks.iter().all(|p| (0.0..=1.0).contains(p)));
    if export::find_ffmpeg().is_some() {
        assert!(
            peaks.iter().any(|p| *p > 0.01),
            "decoded wave should have signal"
        );
        let info = crate::audio::probe_audio(&wav).expect("ffprobe audio info");
        assert!(
            (info.duration - 0.5).abs() < 0.1,
            "duration {}",
            info.duration
        );
        assert_eq!(info.channels, 1);
        assert_eq!(info.sample_rate, 8000);
    }
    let _ = std::fs::remove_file(wav);
}

#[test]
fn test_video_with_audio_imports_both_layers() {
    use crate::state::EditorState;
    use project::LayerSource;
    let Some(ffmpeg) = export::find_ffmpeg() else {
        return;
    };
    if crate::video::find_ffprobe().is_none() {
        return;
    }
    let mp4 = std::env::temp_dir().join("motion_studio_test_av_import.mp4");
    let status = std::process::Command::new(&ffmpeg)
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=64x48:d=0.5:r=10",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=0.5",
            "-c:v",
            "mpeg4",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&mp4)
        .status();
    if !status.is_ok_and(|s| s.success()) || !mp4.is_file() {
        let _ = std::fs::remove_file(&mp4);
        return;
    }
    let mut state = EditorState::new();
    let video_id = state
        .import_media_file(mp4.clone())
        .expect("import video with audio");
    let comp = state.active_composition().expect("active comp");
    assert!(matches!(
        comp.get_layer(&video_id).map(|l| &l.source),
        Some(LayerSource::Video { .. })
    ));
    assert_eq!(state.selected_layer_id.as_deref(), Some(video_id.as_str()));
    let video_out = comp.get_layer(&video_id).expect("video layer").out_point;
    let audio_layer = comp
        .layers
        .iter()
        .find(|l| matches!(&l.source, LayerSource::Audio { .. }))
        .expect("video's audio stream imported as an Audio layer");
    assert!(audio_layer.name.contains("Audio"));
    assert!(audio_layer.out_point.frames() > 0);
    assert!(
        audio_layer.out_point.frames() <= comp.duration.frames(),
        "audio out {} exceeds comp duration {}",
        audio_layer.out_point.frames(),
        comp.duration.frames()
    );
    assert!(
        audio_layer.out_point.frames() <= video_out.frames(),
        "audio out {} exceeds video out {}",
        audio_layer.out_point.frames(),
        video_out.frames()
    );
    let _ = std::fs::remove_file(mp4);
}

#[test]
fn test_long_audio_import_clamps_to_comp_duration() {
    let wav = std::env::temp_dir().join("motion_studio_test_long_audio.wav");
    let mut state = EditorState::new();
    let comp_dur = state
        .active_composition()
        .expect("active comp")
        .duration
        .seconds();
    write_test_wav(&wav, comp_dur as f32 + 2.0);
    let layer_id = state
        .import_media_file(wav.clone())
        .expect("import long audio wav");
    let comp = state.active_composition().expect("active comp");
    let layer = comp.get_layer(&layer_id).expect("audio layer");
    assert_eq!(
        layer.out_point.frames(),
        comp.duration.frames(),
        "audio longer than the comp should clamp to comp duration"
    );
    let _ = std::fs::remove_file(wav);
}

#[test]
fn test_pen_modes_bake_fill_stroke_and_raster_guards() {
    use crate::state::PathDrawMode;
    use project::{Color, LayerSource, ShapeType};
    let mut state = EditorState::new();
    // Stroke-only: transparent fill, colored 4px stroke.
    state.tool_path_mode = PathDrawMode::Stroke;
    state.tool_path_width = 4.0;
    let sid = state
        .pen_press_at(project::Vec2::new(100.0, 100.0), None)
        .expect("drew stroke path");
    // Second point continues the open path (a lone click is degenerate
    // and rasterizes nothing).
    state
        .pen_press_at(project::Vec2::new(200.0, 120.0), None)
        .expect("extended stroke path");
    // Deselect: otherwise the next press continues the open path.
    state.select_layer(None);
    // Fill-only: solid fill, zero width (triangle, so fill covers).
    state.tool_path_mode = PathDrawMode::Fill;
    let fid = state
        .pen_press_at(project::Vec2::new(300.0, 300.0), None)
        .expect("drew fill path");
    state
        .pen_press_at(project::Vec2::new(400.0, 300.0), None)
        .expect("extended fill path");
    state
        .pen_press_at(project::Vec2::new(350.0, 400.0), None)
        .expect("closed fill path");
    let comp = state.active_composition().unwrap().clone();
    for (lid, fill_a, width) in [(&sid, 0.0, 4.0), (&fid, 1.0, 0.0)] {
        let l = comp.get_layer(lid).unwrap();
        if let LayerSource::Shape {
            shape_type:
                ShapeType::Path {
                    fill,
                    stroke,
                    stroke_width,
                    ..
                },
            ..
        } = &l.source
        {
            assert!((fill.value.a - fill_a).abs() < 1e-4, "{lid} fill alpha");
            assert!((stroke_width.value - width).abs() < 1e-4, "{lid} width");
            assert!(stroke.value.a > 0.9, "{lid} stroke color kept");
        } else {
            panic!("{lid} must be a path shape");
        }
    }
    // Stroke setter + width setter round-trip.
    state.select_layer(Some(sid.clone()));
    state
        .set_layer_shape_stroke(&sid, Color::from_hex("#FF0000").unwrap())
        .expect("stroke color");
    state
        .set_layer_shape_stroke_width(&sid, 6.0)
        .expect("stroke width");
    let comp = state.active_composition().unwrap().clone();
    let l = comp.get_layer(&sid).unwrap();
    if let LayerSource::Shape {
        shape_type:
            ShapeType::Path {
                stroke,
                stroke_width,
                ..
            },
        ..
    } = &l.source
    {
        assert!((stroke.value.r - 1.0).abs() < 1e-4);
        assert!((stroke_width.value - 6.0).abs() < 1e-4);
    } else {
        panic!("stroke setters must stick");
    }
    // Raster: stroke-only holds ink despite transparent fill.
    let graph =
        compositor::SceneGraph::from_project(&state.project, &state.active_comp_id).unwrap();
    let evaluator = compositor::LayerStackEvaluator::new();
    let stack = evaluator
        .evaluate_with_project(&graph, &state.project, &state.clock.timecode())
        .unwrap();
    let layer = stack.get_layer(&sid).expect("evaluated").clone();
    let buf = crate::raster::layer::raster_content(&layer, 1920.0, 1080.0).expect("raster");
    assert!(
        buf.px.iter().any(|p| p.a > 0.05),
        "stroke-only must hold ink"
    );
}

#[gpui_kit::test]
fn test_ui_project_panel_media_import_and_assets_listing(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
    });

    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        window.activate_window();
        window.set_window_title("Motion Compositor");
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });

    let app_view = app_view_entity.expect("AppView created");

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        // Verify project panel and import button
        assert!(window.find("project_panel").visible());
        assert!(window.find("project_assets").visible());
        assert!(window.find("import_media_button").visible());
        assert!(window.find("add_solid_button").visible());

        let state_entity = app_view.read(cx).state().clone();

        // Import an image
        let temp_dir = std::env::temp_dir();
        let test_img_path = temp_dir.join("motion_studio_ui_import_test.png");
        let img = image::RgbaImage::new(400, 300);
        img.save(&test_img_path)
            .expect("failed to create test image");

        let layer_id = state_entity.update(cx, |s, cx| {
            let lid = s
                .import_media_file(test_img_path.clone())
                .expect("import succeeded");
            cx.notify();
            lid
        });

        window.render_frame(cx);

        // Verify layer selected and registered
        let state = state_entity.read(cx);
        assert_eq!(state.selected_layer_id.as_deref(), Some(layer_id.as_str()));
        assert!(state.project.assets.iter().any(|a| a.path == test_img_path));

        // Verify canvas rendered new layer
        assert!(window
            .find(SharedString::from(format!("canvas_layer_{layer_id}")))
            .visible());

        let _ = std::fs::remove_file(test_img_path);
    })
    .expect("update_window failed");
}

#[test]
fn test_layer_reordering_and_deletion() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    let initial_count = state.active_composition().unwrap().layers.len();
    assert!(initial_count >= 3);

    let initial_first_id = state.active_composition().unwrap().layers[0].id.clone();
    let initial_second_id = state.active_composition().unwrap().layers[1].id.clone();

    // Select second layer and move it up to index 0
    state.select_layer(Some(initial_second_id.clone()));
    assert!(state.move_selected_layer_up().is_ok());

    // Verify reordering succeeded
    assert_eq!(
        state.active_composition().unwrap().layers[0].id,
        initial_second_id
    );
    assert_eq!(
        state.active_composition().unwrap().layers[1].id,
        initial_first_id
    );

    // Move it back down
    assert!(state.move_selected_layer_down().is_ok());
    assert_eq!(
        state.active_composition().unwrap().layers[0].id,
        initial_first_id
    );
    assert_eq!(
        state.active_composition().unwrap().layers[1].id,
        initial_second_id
    );

    // Delete selected layer
    let deleted_id = state.delete_selected_layer().expect("deleted layer");
    assert_eq!(deleted_id, initial_second_id);
    assert_eq!(
        state.active_composition().unwrap().layers.len(),
        initial_count - 1
    );
    assert!(!state
        .active_composition()
        .unwrap()
        .layers
        .iter()
        .any(|l| l.id == initial_second_id));
}

#[gpui_kit::test]
fn test_viewport_pick_topmost_layer(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    // Accent box sits inside the full-canvas background: picking its
    // interior must return the accent, not the covered background.
    // Frame 0 accent world x-range is [-350, -50], y-range [-150, 150].
    let (boxes, picked) = app_view.read_with(cx, |view, cx| {
        let panels = view.panels().clone();
        panels.viewer.read_with(cx, |panel, _| {
            (panel.pick_boxes.clone(), panel.pick_top_at(-200.0, 0.0))
        })
    });
    assert!(!boxes.is_empty());
    assert_eq!(
        boxes[0].id, "layer_accent",
        "pick order must be topmost-first"
    );
    assert_eq!(picked.as_deref(), Some("layer_accent"));
    // Far corner is background-only.
    let picked_bg = app_view.read_with(cx, |view, cx| {
        let panels = view.panels().clone();
        panels
            .viewer
            .read_with(cx, |panel, _| panel.pick_top_at(-900.0, -500.0))
    });
    assert_eq!(picked_bg.as_deref(), Some("layer_bg"));
}

#[gpui_kit::test]
fn test_tangent_handle_vertical_drag_reshapes_value(cx: &mut TestAppContext) {
    // Up/down drags reshape the value influence (hy), not just time.
    use gpui_kit::point;
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_accent".to_string()));
            if !s.spline_editor_open {
                s.toggle_spline_editor();
            }
            cx.notify();
        });
    });
    // Handle tip value before: k.v + hy * seg_v (segment descends
    // 200 -> -200, so hy itself is segment-relative).
    let before_tip: f32 = app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let k = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .position
            .keyframes()
            .iter()
            .find(|k| (k.time.seconds() - 2.0).abs() < 1e-6)
            .unwrap();
        k.value.x + k.out_tangent.unwrap().y * -400.0
    });
    // Drag the out-handle up: value influence must grow.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let snap = window.find("graph_tan_layer_accent_transform_position_x_2000_out");
        assert!(snap.visible());
        let from = snap.bounds().center();
        window.drag(from, from + point(px(0.0), px(-40.0)), cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let k = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .position
            .keyframes()
            .iter()
            .find(|k| (k.time.seconds() - 2.0).abs() < 1e-6)
            .unwrap()
            .clone();
        let out = k.out_tangent.unwrap();
        let tip = k.value.x + out.y * -400.0;
        assert!(
            tip > before_tip + 10.0,
            "upward handle drag raises the handle tip: {before_tip} -> {tip}"
        );
    });
}

#[gpui_kit::test]
fn test_in_tangent_handle_drag_reshapes(cx: &mut TestAppContext) {
    use gpui_kit::point;
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_accent".to_string()));
            if !s.spline_editor_open {
                s.toggle_spline_editor();
            }
            cx.notify();
        });
    });
    let before: (f32, f32) = app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let k = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .position
            .keyframes()
            .iter()
            .find(|k| (k.time.seconds() - 2.0).abs() < 1e-6)
            .unwrap();
        let it = k.in_tangent.unwrap();
        (it.x, it.y)
    });
    // Drag in-handle to the right: x influence must grow.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let snap = window.find("graph_tan_layer_accent_transform_position_x_2000_in");
        assert!(snap.visible());
        let from = snap.bounds().center();
        window.drag(from, from + point(px(40.0), px(0.0)), cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let k = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .position
            .keyframes()
            .iter()
            .find(|k| (k.time.seconds() - 2.0).abs() < 1e-6)
            .unwrap()
            .clone();
        let it = k.in_tangent.unwrap();
        assert!(
            it.x > before.0,
            "rightward handle drag on in-tangent grows influence: {} -> {}",
            before.0,
            it.x
        );
    });
}

#[test]
fn test_shape_stroke_params_and_linked_size() {
    use crate::state::EditorState;
    use project::LayerSource;

    let mut state = EditorState::new();
    let rid = state
        .add_rectangle_shape_layer(200.0, 100.0, None)
        .expect("rect");
    // Dash / cap / join setters (all three variants share them).
    assert!(state.set_layer_shape_dash(&rid, "dash", 6.0).is_ok());
    assert!(state.set_layer_shape_dash(&rid, "dash_gap", 3.0).is_ok());
    assert!(state.set_layer_shape_dash(&rid, "bogus", 1.0).is_err());
    assert!(state.set_layer_shape_line_cap(&rid, "butt").is_ok());
    assert!(state.set_layer_shape_line_join(&rid, "bevel").is_ok());
    assert!(state.set_layer_shape_line_cap(&rid, "weird").is_ok());
    assert!(state.set_layer_shape_stroke_position(&rid, "outer").is_ok());
    assert!(state.set_layer_shape_stroke_position(&rid, "weird").is_ok());
    let shape_of = |s: &EditorState| {
        s.active_composition()
            .unwrap()
            .get_layer(&rid)
            .unwrap()
            .source
            .clone()
    };
    match shape_of(&state) {
        LayerSource::Shape {
            shape_type:
                project::ShapeType::Rectangle {
                    dash,
                    line_cap,
                    line_join,
                    stroke_position,
                    ..
                },
        } => {
            assert_eq!(dash.value, 6.0);
            assert_eq!(line_cap, "round");
            assert_eq!(line_join, "bevel");
            assert_eq!(stroke_position, "center");
        }
        _ => panic!("expected rectangle"),
    }
    // Position cycles inner -> center -> outer through the pill order.
    assert!(state.set_layer_shape_stroke_position(&rid, "inner").is_ok());
    match shape_of(&state) {
        LayerSource::Shape {
            shape_type:
                project::ShapeType::Rectangle {
                    stroke_position, ..
                },
        } => {
            assert_eq!(stroke_position, "inner");
        }
        _ => panic!("expected rectangle"),
    }
    // Linked Size (the default): editing W scales H proportionally.
    state.select_layer(Some(rid.clone()));
    assert!(state.set_scrub_value("rect_w", 400.0));
    match shape_of(&state) {
        LayerSource::Shape {
            shape_type: project::ShapeType::Rectangle { width, height, .. },
        } => {
            assert_eq!(width.value, 400.0);
            assert_eq!(height.value, 200.0);
        }
        _ => panic!("expected rectangle"),
    }
    // Unlinked: W edits alone.
    state
        .set_layer_shape_size_linked(&rid, false)
        .expect("unlink");
    assert!(state.set_scrub_value("rect_h", 50.0));
    match shape_of(&state) {
        LayerSource::Shape {
            shape_type: project::ShapeType::Rectangle { width, height, .. },
        } => {
            assert_eq!(width.value, 400.0);
            assert_eq!(height.value, 50.0);
        }
        _ => panic!("expected rectangle"),
    }
}

#[test]
fn test_shape_modifier_paths_canonicalize() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    let rid = state
        .add_rectangle_shape_layer(200.0, 100.0, None)
        .expect("rect");
    let graph = project::modifier::ModifierGraph::default();
    // Scrub-keyed bindings fold to the shape.* dialect the evaluator
    // and stopwatches speak.
    state.set_layer_modifier_graph(&rid, "rect_w", graph.clone());
    let comp = state.active_composition().unwrap().clone();
    let layer = comp.get_layer(&rid).unwrap();
    assert!(layer.get_modifier_graph("shape.rect_width").is_some());
    assert!(state.get_layer_modifier_graph(&rid, "rect_w").is_some());
    // Reset via either dialect clears the binding.
    state.remove_layer_modifier_graph(&rid, "rect_w");
    let comp = state.active_composition().unwrap().clone();
    assert!(comp
        .get_layer(&rid)
        .unwrap()
        .get_modifier_graph("shape.rect_width")
        .is_none());
}

#[test]
fn test_null_layer_gizmo_and_transform_links() {
    use crate::state::EditorState;
    use compositor::{LayerStackEvaluator, SceneGraph};
    use project::{LayerSource, NullGizmo, TimeCode};

    let mut state = EditorState::new();
    let nid = state.add_null_layer(None).expect("null");
    let layer = state
        .active_composition()
        .unwrap()
        .get_layer(&nid)
        .unwrap()
        .clone();
    assert!(matches!(layer.source, LayerSource::Null { .. }));
    assert!(layer.is_null());
    // Spawns at the comp center (zero position + zero anchor).
    assert_eq!(layer.transform.position.value, project::Vec2::ZERO);
    assert_eq!(layer.transform.anchor_point.value, project::Vec2::ZERO);
    // Gizmo picker roundtrips every style.
    for g in [NullGizmo::Arrow, NullGizmo::Target, NullGizmo::Diamond] {
        state.set_null_gizmo(&nid, g).expect("gizmo");
        let l = state
            .active_composition()
            .unwrap()
            .get_layer(&nid)
            .unwrap()
            .clone();
        assert!(matches!(l.source, LayerSource::Null { gizmo, .. } if gizmo == g));
    }
    assert!(state.set_null_gizmo("nope", NullGizmo::Arrow).is_err());
    // Gizmo color roundtrips (custom tint).
    let tint = project::Color::from_hex("#30A8FF").unwrap();
    state.set_null_gizmo_color(&nid, tint).expect("gizmo color");
    let l = state
        .active_composition()
        .unwrap()
        .get_layer(&nid)
        .unwrap()
        .clone();
    assert!(matches!(l.source, LayerSource::Null { color, .. } if color == tint));
    assert!(state.set_null_gizmo_color("nope", tint).is_err());
    // Null evaluates (transform intact) but carries no source pixels.
    let cid = state.active_composition().unwrap().id.clone();
    let tc = TimeCode::from_frames(0, 30.0);
    let graph = SceneGraph::from_project(&state.project, &cid).unwrap();
    let stack = LayerStackEvaluator::new().evaluate(&graph, &tc);
    let evaluated = stack.get_layer(&nid).unwrap();
    assert!(matches!(evaluated.source, LayerSource::Null { .. }));
    // Its position resolves as a driver source for graphs/links.
    let mut visited = std::collections::HashSet::new();
    let px = compositor::resolve_property_link_value(
        &graph,
        &nid,
        "transform.position.x",
        &tc,
        &mut visited,
    );
    assert!(px.is_some());
}

#[gpui_kit::test]
fn test_layer_menu_creates_null(cx: &mut TestAppContext) {
    use crate::TopMenu;
    use gpui_kit::test::TestWindowExt;
    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1440.), px(1200.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    // Open the Layer menu and click New Null Layer.
    app_view.update(cx, |view, cx| {
        view.open_menu = Some(TopMenu::Layer);
        cx.notify();
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("menu_new_null").visible());
        window.click("menu_new_null", cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        let nulls = view
            .state
            .read(cx)
            .active_composition()
            .map(|c| c.layers.iter().filter(|l| l.is_null()).count())
            .unwrap_or(0);
        assert_eq!(nulls, 1, "menu must create exactly one null layer");
    });
}

#[test]
fn test_shape_profile_points_sorted_and_clamped() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    let rid = state
        .add_rectangle_shape_layer(200.0, 100.0, None)
        .expect("rect");
    // Add out of order + out of range: stored sorted and clamped.
    assert_eq!(
        state.add_shape_profile_point(&rid, 0.8, 0.2).expect("add"),
        0
    );
    assert_eq!(
        state.add_shape_profile_point(&rid, 0.2, 5.0).expect("add"),
        0
    );
    let pts = |s: &EditorState| match s
        .active_composition()
        .unwrap()
        .get_layer(&rid)
        .unwrap()
        .source
        .clone()
    {
        project::LayerSource::Shape {
            shape_type: project::ShapeType::Rectangle { width_profile, .. },
        } => width_profile,
        _ => panic!("expected rectangle"),
    };
    assert_eq!(pts(&state).len(), 2);
    assert!(pts(&state)[0].x <= pts(&state)[1].x);
    assert_eq!(pts(&state)[0].y, 2.0, "y clamps to range");
    // Move keeps sort (returns new index); remove/reset work.
    assert_eq!(
        state
            .set_shape_profile_point(&rid, 1, 0.1, 1.0)
            .expect("move"),
        0
    );
    assert_eq!(pts(&state).len(), 2);
    state.remove_shape_profile_point(&rid, 0).expect("remove");
    assert_eq!(pts(&state).len(), 1);
    assert!(state.remove_shape_profile_point(&rid, 9).is_err());
    state.reset_shape_profile(&rid).expect("reset");
    assert!(pts(&state).is_empty());
}

#[test]
fn test_stroke_editor_seed_opaque() {
    // Transparent current = "no color chosen yet": picking must yield
    // a visible stroke, so alpha seeds to opaque. Explicit opacity and
    // the legacy transparent look (via the A slider) are untouched.
    let t = project::Color::rgba(1.0, 0.0, 0.0, 0.0);
    let seeded = crate::panels::stroke_editor_seed(t);
    assert_eq!(
        (seeded.r, seeded.g, seeded.b, seeded.a),
        (1.0, 0.0, 0.0, 1.0)
    );
    let o = project::Color::rgba(0.0, 1.0, 0.0, 0.5);
    assert_eq!(crate::panels::stroke_editor_seed(o), o);
}

#[gpui_kit::test]
fn test_shape_tool_flyout_lists_five_and_picks_triangle(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    // Right-click the top-bar shape slot opens the 5-variant flyout.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("top_tool_btn_shape").visible());
        window.right_click("top_tool_btn_shape", cx);
        window.render_frame(cx);
        for id in [
            "top_flyout_rectangle",
            "top_flyout_ellipse",
            "top_flyout_triangle",
            "top_flyout_polygon",
            "top_flyout_star",
        ] {
            assert!(window.find(id).visible(), "{id} must show in the flyout");
        }
        window.click("top_flyout_triangle", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    assert_eq!(
        app_view.read_with(cx, |view, cx| view.state().read(cx).active_tool),
        crate::state::EditorTool::ShapeTriangle
    );
    // Left-clicking the slot again advances within the group (same as Q).
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("top_tool_btn_shape", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    assert_eq!(
        app_view.read_with(cx, |view, cx| view.state().read(cx).active_tool),
        crate::state::EditorTool::ShapePolygon
    );
    // Variant memory: leaving the group and clicking the slot restores
    // the last variant (Star), not Rectangle.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("top_tool_btn_shape").visible());
        window.right_click("top_tool_btn_shape", cx);
        window.render_frame(cx);
        for id in [
            "top_flyout_rectangle",
            "top_flyout_ellipse",
            "top_flyout_triangle",
            "top_flyout_polygon",
            "top_flyout_star",
        ] {
            assert!(
                window.find(id).visible(),
                "{id} must show in the top flyout"
            );
        }
        window.click("top_flyout_star", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    assert_eq!(
        app_view.read_with(cx, |view, cx| view.state().read(cx).active_tool),
        crate::state::EditorTool::ShapeStar
    );
    // Leaving the group and clicking the slot restores the last
    // variant (Star), not Rectangle.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.set_tool(crate::state::EditorTool::Move);
            cx.notify();
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("top_tool_btn_shape", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    assert_eq!(
        app_view.read_with(cx, |view, cx| view.state().read(cx).active_tool),
        crate::state::EditorTool::ShapeStar
    );
}

#[gpui_kit::test]
fn test_shape_stroke_section_renders(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            let rid = s
                .add_rectangle_shape_layer(200.0, 100.0, None)
                .expect("rect");
            s.select_layer(Some(rid));
            cx.notify();
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        for id in [
            "rect_size_link",
            "shape_line_cap",
            "shape_line_join",
            "shape_trim_path_add",
            "shape_dash_field",
            "shape_dash_gap_field",
            "shape_dash_offset_field",
        ] {
            assert!(
                window.find(id).visible(),
                "{id} must render in the shape panel"
            );
        }
        // Adding trim swaps the button for bound Start/End/Offset rows.
        window.click("shape_trim_path_add", cx);
        window.render_frame(cx);
        for id in [
            "stroke_param_start_fx_trim_path_1",
            "stroke_param_end_fx_trim_path_1",
            "stroke_param_offset_fx_trim_path_1",
        ] {
            assert!(
                window.find(id).visible(),
                "{id} must appear after Add Trim Path"
            );
        }
        // Position pill cycles center -> outer and commits to the model.
        assert!(window.find("shape_stroke_position").visible());
        window.click("shape_stroke_position", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let layer = state
            .active_composition()
            .unwrap()
            .get_layer(state.selected_layer_id.as_deref().unwrap())
            .unwrap()
            .clone();
        match layer.source {
            project::LayerSource::Shape {
                shape_type:
                    project::ShapeType::Rectangle {
                        stroke_position, ..
                    },
            } => {
                assert_eq!(stroke_position, "outer");
            }
            _ => panic!("expected rectangle"),
        }
    });
}

#[gpui_kit::test]
fn test_shape_stroke_ui_drives_model(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            let rid = s
                .add_rectangle_shape_layer(200.0, 100.0, None)
                .expect("rect");
            s.select_layer(Some(rid.clone()));
            // Fill to none, exactly like the None tab.
            s.set_layer_shape_fill(&rid, project::Color::TRANSPARENT)
                .expect("fill none");
            cx.notify();
        });
    });
    // Stroke Width is a scrub field now (no +/- steppers): it renders
    // with the model value, and the same key commits back through.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("shape_stroke_w_field").visible());
    })
    .expect("update_window failed");
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            assert!(s.set_scrub_value("shape_stroke_width", 2.0));
            cx.notify();
        });
    });
    // Model must hold width 2 now.
    let width = app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let layer = state
            .active_composition()
            .unwrap()
            .get_layer(state.selected_layer_id.as_deref().unwrap())
            .unwrap()
            .clone();
        match layer.source {
            project::LayerSource::Shape {
                shape_type: project::ShapeType::Rectangle { stroke_width, .. },
            } => stroke_width.value,
            _ => panic!("expected rectangle"),
        }
    });
    assert_eq!(width, 2.0, "scrub commit must set width 2");
    // Opening the stroke editor seeds opaque into the model when the
    // stroke is still transparent (otherwise every pick keeps alpha 0
    // and stays invisible).
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("shape_stroke_wheel", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    let seeded = app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let layer = state
            .active_composition()
            .unwrap()
            .get_layer(state.selected_layer_id.as_deref().unwrap())
            .unwrap()
            .clone();
        match layer.source {
            project::LayerSource::Shape {
                shape_type: project::ShapeType::Rectangle { stroke, .. },
            } => stroke.value,
            _ => panic!("expected rectangle"),
        }
    });
    assert_eq!(seeded.a, 1.0, "opening the editor must seed opaque alpha");
    // Stroke color via the same setter the picker commits through,
    // then rasterize the app's evaluated frame: outline must ink.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            let rid = s.selected_layer_id.clone().expect("selection");
            s.set_layer_shape_stroke(&rid, project::Color::rgb(1.0, 0.0, 0.0))
                .expect("stroke color");
            cx.notify();
        });
    });
    let ink = app_view.read_with(cx, |view, cx| {
        use std::collections::HashMap;
        let state = view.state().read(cx);
        let eval = state.evaluate_current_frame().expect("eval");
        let lid = state.selected_layer_id.clone().expect("selection");
        let layer = eval.get_layer(&lid).expect("evaluated layer").clone();
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (base_w, base_h) =
            crate::raster::layer::layer_base_dims(&layer, 1920.0, 1080.0, &assets);
        let (buf, _avg, _empty) =
            crate::raster::rasterize_layer(crate::raster::RasterizeLayerArgs {
                layer: &layer,
                base_w,
                base_h,
                out_w: 64,
                out_h: 64,
                comp_w: 1920.0,
                comp_h: 1080.0,
                backdrop: project::Color::BLACK,
                backdrop_buf: None,
                time_s: 0.0,
                frame: 0,
                playing: false,
                duration_s: 5.0,
                assets: &assets,
                stack: None,
            });
        buf.px.iter().filter(|p| p.r > 0.5 && p.a > 0.1).count()
    });
    assert!(ink > 50, "red stroke must rasterize red pixels, got {ink}");
    // Same flow for a pen path (closed triangle, fill none): the
    // outline must rasterize through app evaluation too.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            let comp = s.active_composition_mut().expect("comp");
            let fps = comp.frame_rate;
            let dur = comp.duration;
            let layer = project::Layer::shape(
                "path_stroke_e2e",
                "P",
                project::ShapeType::Path {
                    path_data: "M 20 20 L 120 20 L 70 90 Z".to_string(),
                    fill: project::Property::new("Fill", project::Color::TRANSPARENT),
                    fill_gradient: None,
                    stroke: project::Property::new("Stroke", project::Color::rgb(1.0, 0.0, 0.0)),
                    stroke_width: project::Property::new("Stroke Width", 6.0),
                    line_cap: "round".to_string(),
                    line_join: "round".to_string(),
                    stroke_position: "center".to_string(),
                    dash: project::Property::new("Dash", 0.0),
                    dash_gap: project::Property::new("Dash Gap", 0.0),
                    dash_offset: project::Property::new("Dash Offset", 0.0),
                    width_profile: Vec::new(),
                },
                project::TimeCode::zero(fps),
                dur,
            );
            comp.add_layer(layer).expect("add path");
            s.select_layer(Some("path_stroke_e2e".to_string()));
            cx.notify();
        });
    });
    let path_ink = app_view.read_with(cx, |view, cx| {
        use std::collections::HashMap;
        let state = view.state().read(cx);
        let eval = state.evaluate_current_frame().expect("eval");
        let layer = eval
            .get_layer("path_stroke_e2e")
            .expect("evaluated path")
            .clone();
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (base_w, base_h) =
            crate::raster::layer::layer_base_dims(&layer, 1920.0, 1080.0, &assets);
        let (buf, _avg, _empty) =
            crate::raster::rasterize_layer(crate::raster::RasterizeLayerArgs {
                layer: &layer,
                base_w,
                base_h,
                out_w: 128,
                out_h: 128,
                comp_w: 1920.0,
                comp_h: 1080.0,
                backdrop: project::Color::BLACK,
                backdrop_buf: None,
                time_s: 0.0,
                frame: 0,
                playing: false,
                duration_s: 5.0,
                assets: &assets,
                stack: None,
            });
        buf.px.iter().filter(|p| p.r > 0.5 && p.a > 0.1).count()
    });
    assert!(
        path_ink > 50,
        "pen path stroke must rasterize red pixels, got {path_ink}"
    );
}

#[gpui_kit::test]
fn test_fill_gradient_tab_commits_model_and_edits_stops(cx: &mut TestAppContext) {
    // Three-mode picker Gradient tab: commits a real fill gradient,
    // then bar-click adds a stop, right-click deletes, angle steps.
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    // Tall window: the inline stop editor lengthens the inspector, and
    // the reverse button must stay on-screen to click.
    let handle = cx.open_window(size(px(1440.), px(1600.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    let text_id = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            let tid = s.add_text_layer("Gradient Text", None).unwrap();
            s.select_layer(Some(tid.clone()));
            tid
        })
    });
    // Keep the fill group on-screen (off-viewport clicks can't land).
    app_view.update(cx, |view, cx| {
        view.panels().properties.update(cx, |this, cx| {
            for key in ["font", "character", "paragraph"] {
                this.text_collapsed.insert(key);
            }
            cx.notify();
        });
    });
    // No gradient before entering the tab.
    assert!(app_view.read_with(cx, |view, cx| {
        view.state()
            .read(cx)
            .layer_fill_gradient(&text_id, "text_fill")
            .is_none()
    }));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("text_fill_swatch", cx);
    })
    .expect("update_window failed");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("text_fill_tab_gradient").visible());
        window.click("text_fill_btn_gradient", cx);
    })
    .expect("update_window failed");
    // Model now holds a seeded two-stop gradient; editor mounted.
    let g = app_view.read_with(cx, |view, cx| {
        view.state()
            .read(cx)
            .layer_fill_gradient(&text_id, "text_fill")
    });
    assert_eq!(g.as_ref().map(|g| g.stops.len()), Some(2));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("gradient_bar_text_fill").visible());
        assert!(window.find("gradient_stop_text_fill_0").visible());
        assert!(window.find("gradient_stop_text_fill_1").visible());
        assert!(window.find("text_fill_grad_angle_value").visible());
    })
    .expect("update_window failed");
    // Angle stepper commits to the model.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("text_fill_grad_angle_plus", cx);
    })
    .expect("update_window failed");
    assert_eq!(
        app_view
            .read_with(cx, |view, cx| {
                view.state()
                    .read(cx)
                    .layer_fill_gradient(&text_id, "text_fill")
            })
            .map(|g| g.angle),
        Some(105.0)
    );
    // Bar click at 50% adds a stop there and selects it.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let b = window.find("gradient_bar_text_fill").bounds();
        let w = b.size.width / px(1.0);
        window.click_at(
            "gradient_bar_text_fill",
            gpui::point(px(w * 0.5), px(11.0)),
            cx,
        );
    })
    .expect("update_window failed");
    let g = app_view
        .read_with(cx, |view, cx| {
            view.state()
                .read(cx)
                .layer_fill_gradient(&text_id, "text_fill")
        })
        .expect("gradient present");
    assert_eq!(g.stops.len(), 3);
    assert!((g.stops[1].offset - 0.5).abs() < 0.03, "{g:?}");
    assert!(app_view.read_with(cx, |view, cx| {
        view.panels()
            .properties
            .read(cx)
            .color_picker_gradient_stop
            .get("text_fill")
            .copied()
            == Some(1)
    }));
    // Right-click the middle diamond deletes it (back to two).
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.right_click("gradient_stop_text_fill_1", cx);
    })
    .expect("update_window failed");
    assert_eq!(
        app_view
            .read_with(cx, |view, cx| {
                view.state()
                    .read(cx)
                    .layer_fill_gradient(&text_id, "text_fill")
            })
            .map(|g| g.stops.len()),
        Some(2)
    );
    // Two-stop minimum: deleting again is refused.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.right_click("gradient_stop_text_fill_0", cx);
    })
    .expect("update_window failed");
    assert_eq!(
        app_view
            .read_with(cx, |view, cx| {
                view.state()
                    .read(cx)
                    .layer_fill_gradient(&text_id, "text_fill")
            })
            .map(|g| g.stops.len()),
        Some(2)
    );
    // Reverse mirrors the stored stops end-for-end.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("gradient_reverse_text_fill", cx);
    })
    .expect("update_window failed");
    assert_eq!(
        app_view
            .read_with(cx, |view, cx| {
                view.state()
                    .read(cx)
                    .layer_fill_gradient(&text_id, "text_fill")
            })
            .map(|g| g.stops[0].offset),
        Some(1.0)
    );
    // Back to Color clears the model gradient.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("text_fill_btn_color", cx);
    })
    .expect("update_window failed");
    assert!(app_view.read_with(cx, |view, cx| {
        view.state()
            .read(cx)
            .layer_fill_gradient(&text_id, "text_fill")
            .is_none()
    }));
}

#[gpui_kit::test]
fn test_gradient_stop_drag_moves_and_bar_adds(cx: &mut TestAppContext) {
    // Effect ramp editor: diamond drag moves the stop (one undo step),
    // bar click adds a stop at the click position.
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    let (lid, ramp) = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            s.select_layer(Some("layer_accent".to_string()));
            let ramp = s
                .add_effect_to_selected_layer(project::EffectType::gradient_ramp(
                    project::Color::BLACK,
                    project::Color::WHITE,
                    90.0,
                ))
                .unwrap();
            ("layer_accent".to_string(), ramp)
        })
    });
    app_view.update(cx, |view, cx| {
        view.panels().properties.update(cx, |this, cx| {
            this.source_expanded = false;
            this.transform_expanded = false;
            this.switches_expanded = false;
            this.tools_expanded = false;
            cx.notify();
        });
    });
    let stops_of = |app_view: &Entity<AppView>, cx: &TestAppContext| {
        app_view.read_with(cx, |view, cx| {
            view.state()
                .read(cx)
                .active_composition()
                .unwrap()
                .get_layer(&lid)
                .unwrap()
                .get_effect(&ramp)
                .unwrap()
                .effect_type
                .gradient_ramp_stops()
                .unwrap()
        })
    };
    assert_eq!(stops_of(&app_view, cx).len(), 2);
    // Drag stop 0 onto the bar center: offset lands near 0.5.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Cards start expanded.
        // Dual-ring diamonds: outer ring + color core render per stop.
        for i in 0..2 {
            assert!(window
                .find(SharedString::from(format!("gradient_stop{i}_{ramp}")))
                .visible());
            assert!(
                window
                    .find(SharedString::from(format!("gradient_stop{i}_{ramp}_core")))
                    .visible(),
                "stop {i} must render its color core"
            );
        }
        window.drag_to(
            SharedString::from(format!("gradient_stop0_{ramp}")),
            SharedString::from(format!("gradient_bar_{ramp}")),
            cx,
        );
    })
    .expect("update_window failed");
    let stops = stops_of(&app_view, cx);
    assert!((stops[0].offset - 0.5).abs() < 0.06, "{stops:?}");
    // Bar click at 75% adds a third stop there.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let bar = SharedString::from(format!("gradient_bar_{ramp}"));
        let b = window.find(bar.clone()).bounds();
        let w = b.size.width / px(1.0);
        window.click_at(bar, gpui::point(px(w * 0.75), px(11.0)), cx);
    })
    .expect("update_window failed");
    let stops = stops_of(&app_view, cx);
    assert_eq!(stops.len(), 3);
    assert!((stops[1].offset - 0.75).abs() < 0.05, "{stops:?}");
}

#[gpui_kit::test]
fn test_solid_gradient_tab_commits_model(cx: &mut TestAppContext) {
    // Solid fill picker Gradient tab commits a model gradient too.
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1440.), px(1200.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_bg".to_string()));
            cx.notify();
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("solid_color_swatch", cx);
    })
    .expect("update_window failed");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("solid_color_tab_gradient").visible());
        window.click("solid_color_btn_gradient", cx);
    })
    .expect("update_window failed");
    assert_eq!(
        app_view.read_with(cx, |view, cx| {
            view.state()
                .read(cx)
                .layer_fill_gradient("layer_bg", "solid_color")
                .map(|g| g.stops.len())
        }),
        Some(2)
    );
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("gradient_bar_solid_color").visible());
    })
    .expect("update_window failed");
}

#[test]
fn test_precompose_identity_matte_preserve_and_interp_noop() {
    use crate::state::EditorState;
    use project::{BlendMode, KeyframeInterpolation, LayerSource, TrackMatteMode};

    let mut state = EditorState::new();

    // No-op interpolation sets (missing property / no keyframes) push no undo step.
    assert!(!state.can_undo());
    state.set_property_interpolation("layer_accent", "effect:nope:x", KeyframeInterpolation::Hold);
    assert!(!state.can_undo());

    // Mode-only matte change preserves the explicit target.
    state.set_layer_track_matte(
        "layer_accent",
        TrackMatteMode::Alpha,
        Some("layer_bg".to_string()),
    );
    state.set_layer_track_matte("layer_accent", TrackMatteMode::Luma, None);
    let layer = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap();
    assert_eq!(layer.matte_mode, TrackMatteMode::Luma);
    assert_eq!(layer.matte_layer_id.as_deref(), Some("layer_bg"));

    // Pre-compose: parent keeps transform/opacity/blend, inner is identity,
    // and timing starts at inner t=0 with no parent start offset.
    let new_id = state.precompose_layer("layer_accent").expect("precompose");
    let parent = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap();
    assert!(
        matches!(parent.source, LayerSource::NestedComposition { ref composition_id } if composition_id == &new_id)
    );
    assert_eq!(parent.start_offset, None);
    let inner_comp = state.project.get_composition(&new_id).unwrap();
    let inner = inner_comp.layers.first().unwrap();
    assert_eq!(inner.blend_mode, BlendMode::Normal);
    assert_eq!(inner.opacity.value(), &100.0);
    assert_eq!(inner.transform.position.value(), &project::Vec2::ZERO);
    assert_eq!(inner.in_point.seconds(), 0.0);
}
#[test]
fn test_large_imported_image_centers_on_decoded_pixels() {
    use crate::state::EditorState;

    // Images larger than the old 2048px preview cap must decode at native
    // size so the drawn box and the pivot agree with the stored anchor.
    let path = std::env::temp_dir().join("motion_studio_test_large_import.png");
    image::RgbaImage::from_pixel(3000, 2000, image::Rgba([10, 20, 30, 255]))
        .save(&path)
        .expect("write large test image");

    let mut state = EditorState::new();
    let lid = state.import_media_file(path).expect("import large image");

    let layer = state.active_composition().unwrap().get_layer(&lid).unwrap();
    let asset_id = match &layer.source {
        project::LayerSource::Image { asset_id } => asset_id.clone(),
        other => panic!("expected image layer, got {other:?}"),
    };
    let mut assets = std::collections::HashMap::new();
    let decoded =
        crate::raster::decoded_asset(&mut assets, &asset_id, &state.project.assets[0].path)
            .expect("decode imported image");
    assert_eq!((decoded.width(), decoded.height()), (3000, 2000));

    let stack = state.evaluate_current_frame().expect("evaluate");
    let lay = stack.get_layer(&lid).expect("evaluated layer");
    let (bw, bh) = crate::raster::layer_base_dims(lay, 1920.0, 1080.0, &assets);
    let bbox = lay.local_to_world_bbox(&compositor::BoundingBox2D::from_origin_size(
        project::Vec2::ZERO,
        project::Vec2::new(bw, bh),
    ));
    let center = (bbox.min + bbox.max) * 0.5;
    assert!(
        center.x.abs() < 0.01 && center.y.abs() < 0.01,
        "content center {center:?}"
    );
    let layer = state.active_composition().unwrap().get_layer(&lid).unwrap();
    assert_eq!(
        *layer.transform.anchor_point.value(),
        project::Vec2::new(1500.0, 1000.0)
    );
}

#[test]
fn test_pivot_tracks_pen_bbox_and_text_growth() {
    use crate::state::EditorState;

    // Pen path: pivot tracks the bounding-box center as points are added,
    // while the drawn points stay world-fixed (pos-anchor stays zero).
    let mut state = EditorState::new();
    let pid = state
        .pen_press_at(project::Vec2::new(10.0, 10.0), None)
        .expect("first point");
    state
        .pen_press_at(project::Vec2::new(110.0, 60.0), Some(pid.clone()))
        .expect("second point");
    let layer = state.active_composition().unwrap().get_layer(&pid).unwrap();
    assert_eq!(
        *layer.transform.anchor_point.value(),
        project::Vec2::new(60.0, 35.0)
    );
    assert_eq!(
        *layer.transform.position.value(),
        project::Vec2::new(60.0, 35.0)
    );

    // Text: growing the font recenters the pivot on the new drawn box,
    // position unchanged.
    let tid = state.add_text_layer("Hello", None).expect("text");
    let before = *state
        .active_composition()
        .unwrap()
        .get_layer(&tid)
        .unwrap()
        .transform
        .anchor_point
        .value();
    state.set_layer_font_size(&tid, 96.0).unwrap();
    let layer = state.active_composition().unwrap().get_layer(&tid).unwrap();
    let after = *layer.transform.anchor_point.value();
    assert!(
        (after.x - before.x - 72.0).abs() < 0.01 && (after.y - before.y - 33.6).abs() < 0.01,
        "anchor {before:?} -> {after:?}"
    );
    assert_eq!(*layer.transform.position.value(), project::Vec2::ZERO);
}
#[test]
fn test_centered_pivot_follows_outer_stroke_and_size() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    let rid = state
        .add_rectangle_shape_layer(300.0, 200.0, None)
        .expect("rect");
    let anchor_pos = |s: &EditorState| {
        let l = s.active_composition().unwrap().get_layer(&rid).unwrap();
        (
            *l.transform.anchor_point.value(),
            *l.transform.position.value(),
        )
    };
    // Spawns centered: pivot at drawn center, position at comp center.
    assert_eq!(
        anchor_pos(&state),
        (project::Vec2::new(150.0, 100.0), project::Vec2::ZERO)
    );

    // Outer stroke grows the drawn box by the pad: pivot follows,
    // position (and thus the drawn rect) stays put.
    state
        .set_layer_shape_stroke_position(&rid, "outer")
        .unwrap();
    state.set_layer_shape_stroke_width(&rid, 20.0).unwrap();
    assert_eq!(
        anchor_pos(&state),
        (project::Vec2::new(170.0, 120.0), project::Vec2::ZERO)
    );

    // Growing the rect by 100px wide moves the pivot by half of that.
    state
        .set_layer_rect_dimensions(&rid, 400.0, 200.0, 0.0)
        .unwrap();
    assert_eq!(
        anchor_pos(&state),
        (project::Vec2::new(220.0, 120.0), project::Vec2::ZERO)
    );

    // A deliberately off-center pivot is left alone by later growth.
    state.set_layer_anchor(&rid, project::Vec2::new(10.0, 10.0));
    state.set_layer_shape_stroke_width(&rid, 40.0).unwrap();
    assert_eq!(anchor_pos(&state).0, project::Vec2::new(10.0, 10.0));
}
#[test]
fn test_layer_controls_mutations() {
    use crate::state::EditorState;
    use project::{BlendMode, TrackMatteMode};

    let mut state = EditorState::new();
    let layer_id = "layer_accent";

    // Blend mode
    state.set_layer_blend_mode(layer_id, BlendMode::Multiply);
    assert_eq!(
        state
            .active_composition()
            .unwrap()
            .get_layer(layer_id)
            .unwrap()
            .blend_mode,
        BlendMode::Multiply
    );

    // Track Matte
    state.set_layer_track_matte(
        layer_id,
        TrackMatteMode::Alpha,
        Some("layer_bg".to_string()),
    );
    let layer = state
        .active_composition()
        .unwrap()
        .get_layer(layer_id)
        .unwrap();
    assert_eq!(layer.matte_mode, TrackMatteMode::Alpha);
    assert_eq!(layer.matte_layer_id.as_deref(), Some("layer_bg"));

    // Parenting: child cleanly inherits the parent's transform changes
    assert!(state.set_layer_parent(layer_id, Some("layer_bg".to_string())));
    assert_eq!(
        state
            .active_composition()
            .unwrap()
            .get_layer(layer_id)
            .unwrap()
            .parent_id
            .as_deref(),
        Some("layer_bg")
    );
    let parent_world = state.layer_world_matrix_fast("layer_bg").unwrap();
    let child_world = state.layer_world_matrix_fast(layer_id).unwrap();
    let (anchor, pos, scale, rot) = state
        .active_composition()
        .unwrap()
        .get_layer(layer_id)
        .unwrap()
        .transform
        .evaluate_at(&state.clock.timecode());
    let child_local =
        compositor::AffineTransform2D::from_transform_components(pos, scale, rot, anchor);
    let expected_child_world = parent_world * child_local;
    for (a, b) in [
        expected_child_world.a,
        expected_child_world.b,
        expected_child_world.c,
        expected_child_world.d,
        expected_child_world.tx,
        expected_child_world.ty,
    ]
    .iter()
    .zip(
        [
            child_world.a,
            child_world.b,
            child_world.c,
            child_world.d,
            child_world.tx,
            child_world.ty,
        ]
        .iter(),
    ) {
        assert!(
            (a - b).abs() < 1e-3,
            "{expected_child_world:?} vs {child_world:?}"
        );
    }
    // Any layer can be a parent; cycle rejection
    assert!(
        !state.set_layer_parent("layer_bg", Some(layer_id.to_string())),
        "child-as-parent must cycle-reject"
    );
    assert!(
        !state.set_layer_parent(layer_id, Some(layer_id.to_string())),
        "self-parent must reject"
    );
    assert!(
        !state.set_layer_parent(layer_id, Some("nope".to_string())),
        "missing parent must reject"
    );
    assert!(state.set_layer_parent(layer_id, None));
    assert_eq!(
        state
            .active_composition()
            .unwrap()
            .get_layer(layer_id)
            .unwrap()
            .parent_id,
        None
    );

    // Lock
    state.toggle_layer_lock(layer_id);
    assert!(state
        .active_composition()
        .unwrap()
        .get_layer(layer_id)
        .unwrap()
        .is_locked());
}

#[test]
fn test_mask_shape_numeric_and_full_size() {
    use crate::state::EditorState;
    use project::MaskShapeKind;

    let mut state = EditorState::new();
    let mid = state.add_mask_to_layer("layer_accent").unwrap();
    // Numeric rectangle.
    state
        .set_mask_shape_numeric(crate::state::masks::MaskShapeNumericArgs {
            layer_id: "layer_accent",
            mask_id: &mid,
            kind: MaskShapeKind::Rectangle,
            x: 10.0,
            y: 20.0,
            w: 100.0,
            h: 50.0,
        })
        .unwrap();
    let path = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .get_mask(&mid)
        .unwrap()
        .path
        .value
        .clone();
    let (mn, mx) = path.bounds().unwrap();
    assert!((mn.x - 10.0).abs() < 1e-3 && (mn.y - 20.0).abs() < 1e-3);
    assert!((mx.x - 110.0).abs() < 1e-3 && (mx.y - 70.0).abs() < 1e-3);
    // Numeric ellipse in the same box.
    state
        .set_mask_shape_numeric(crate::state::masks::MaskShapeNumericArgs {
            layer_id: "layer_accent",
            mask_id: &mid,
            kind: MaskShapeKind::Ellipse,
            x: 10.0,
            y: 20.0,
            w: 100.0,
            h: 50.0,
        })
        .unwrap();
    let path = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .get_mask(&mid)
        .unwrap()
        .path
        .value
        .clone();
    let (mn, mx) = path.bounds().unwrap();
    assert!((mn.x - 10.0).abs() < 1.0 && (mx.x - 110.0).abs() < 1.0);
    assert!((mn.y - 20.0).abs() < 1.0 && (mx.y - 70.0).abs() < 1.0);
    // Full-layer mask on the 300x300 accent solid.
    let full = state.add_layer_sized_mask("layer_accent").unwrap();
    let path = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .get_mask(&full)
        .unwrap()
        .path
        .value
        .clone();
    let (mn, mx) = path.bounds().unwrap();
    assert!((mx.x - mn.x - 300.0).abs() < 1e-3 && (mx.y - mn.y - 300.0).abs() < 1e-3);
}

#[test]
fn test_mask_rename_and_lock() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    let mid = state.add_mask_to_layer("layer_accent").unwrap();
    state
        .rename_mask("layer_accent", &mid, "Hero Window")
        .unwrap();
    assert_eq!(
        state
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .get_mask(&mid)
            .unwrap()
            .name,
        "Hero Window"
    );
    state.rename_mask("layer_accent", &mid, "   ").unwrap();
    assert_eq!(
        state
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .get_mask(&mid)
            .unwrap()
            .name,
        "Mask"
    );
    // Locked masks reject geometry edits but allow enable toggles.
    state.set_mask_locked("layer_accent", &mid, true).unwrap();
    assert!(state
        .move_mask_point_live("layer_accent", &mid, 0, project::Vec2::new(1.0, 1.0))
        .is_err());
    assert!(state
        .append_mask_point("layer_accent", &mid, project::Vec2::new(1.0, 1.0))
        .is_err());
    assert!(state.cycle_mask_mode("layer_accent", &mid).is_err());
    assert!(state.toggle_mask_enabled("layer_accent", &mid).is_ok());
    state.set_mask_locked("layer_accent", &mid, false).unwrap();
    assert!(state.cycle_mask_mode("layer_accent", &mid).is_ok());
}

#[test]
fn test_shape_and_motion_path_to_mask() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    // Shape path (200x100 rect) becomes a mask path with equal bounds.
    let rect = state.add_rectangle_shape_layer(200.0, 100.0, None).unwrap();
    let mid = state.shape_path_to_mask(&rect, &rect).unwrap();
    let path = state
        .active_composition()
        .unwrap()
        .get_layer(&rect)
        .unwrap()
        .get_mask(&mid)
        .unwrap()
        .path
        .value
        .clone();
    let (mn, mx) = path.bounds().unwrap();
    assert!((mx.x - mn.x - 200.0).abs() < 1e-3 && (mx.y - mn.y - 100.0).abs() < 1e-3);
    assert!(!state.shape_path_to_mask("layer_bg", &rect).is_ok());
    // Accent position keys (3 bezier keys) become motion-mask keys.
    let mmid = state
        .motion_path_to_mask("layer_accent", "layer_accent")
        .unwrap();
    let mask = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .get_mask(&mmid)
        .unwrap()
        .clone();
    assert!(mask.path.is_animated());
    assert_eq!(mask.path.keyframes().len(), 3);
    assert_eq!(mask.path.value.points.len(), 3);
}

#[test]
fn test_auto_trace_solid_and_text_to_masks() {
    use crate::state::EditorState;
    use project::{AutoTraceOptions, TraceRange};

    let mut state = EditorState::new();
    // Solid accent (full-bleed alpha) traces to exactly one island.
    let ids = state
        .auto_trace_masks("layer_accent", &AutoTraceOptions::default())
        .unwrap();
    assert_eq!(ids.len(), 1);
    let mask = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .get_mask(&ids[0])
        .unwrap()
        .clone();
    assert_eq!(mask.mode, project::MaskMode::Add);
    assert!(mask.path.is_animated());
    // Work-area range also works (capped internally).
    let wa = AutoTraceOptions {
        range: TraceRange::WorkArea,
        ..Default::default()
    };
    assert!(!state
        .auto_trace_masks("layer_accent", &wa)
        .unwrap()
        .is_empty());
    // Text layer becomes a masked solid; source hides.
    let text = state.add_text_layer("Hi", None).unwrap();
    let (solid, tmasks) = state.create_masks_from_text(&text).unwrap();
    assert!(!tmasks.is_empty());
    let comp = state.active_composition().unwrap();
    assert!(!comp.get_layer(&text).unwrap().visible);
    assert!(comp
        .get_layer(&solid)
        .unwrap()
        .get_mask(&tmasks[0])
        .is_some());
    assert_eq!(state.selected_layer_id.as_deref(), Some(solid.as_str()));
}

#[test]
fn test_mask_lifecycle_and_path_animation() {
    use crate::state::EditorState;
    use project::{MaskMode, Vec2};

    let mut state = EditorState::new();
    let layer_id = "layer_accent";

    // Add + configure.
    let mid = state.add_mask_to_layer(layer_id).expect("mask added");
    assert!(state
        .active_composition()
        .unwrap()
        .get_layer(layer_id)
        .unwrap()
        .has_masks());
    state.cycle_mask_mode(layer_id, &mid).expect("mode cycled");
    assert_eq!(
        state
            .active_composition()
            .unwrap()
            .get_layer(layer_id)
            .unwrap()
            .get_mask(&mid)
            .unwrap()
            .mode,
        MaskMode::Subtract
    );
    // Direct set (Combobox commit path) + label round-trip.
    state
        .set_mask_mode(layer_id, &mid, MaskMode::Intersect)
        .expect("mode set");
    assert_eq!(
        state
            .active_composition()
            .unwrap()
            .get_layer(layer_id)
            .unwrap()
            .get_mask(&mid)
            .unwrap()
            .mode,
        MaskMode::Intersect
    );
    assert_eq!(
        MaskMode::from_label("Difference"),
        Some(MaskMode::Difference)
    );
    assert_eq!(MaskMode::from_label("Bogus"), None);
    state
        .toggle_mask_invert(layer_id, &mid)
        .expect("invert toggled");
    assert!(
        state
            .active_composition()
            .unwrap()
            .get_layer(layer_id)
            .unwrap()
            .get_mask(&mid)
            .unwrap()
            .invert
    );
    assert!(state
        .nudge_mask_param(layer_id, &mid, "feather", 6.0)
        .is_ok());
    assert!(!state.nudge_mask_param(layer_id, &mid, "nope", 1.0).is_ok());
    // Mask's own transform routes through the same param funnel.
    assert!(state
        .nudge_mask_param(layer_id, &mid, "position.x", 12.0)
        .is_ok());
    assert!(state
        .toggle_mask_param_animation(layer_id, &mid, "rotation")
        .is_ok());
    {
        let m = state
            .active_composition()
            .unwrap()
            .get_layer(layer_id)
            .unwrap()
            .get_mask(&mid)
            .unwrap()
            .clone();
        assert_eq!(m.transform.position.value.x, 12.0);
        assert!(m.transform.rotation.is_animated());
    }

    // Node edits.
    let before = state
        .active_composition()
        .unwrap()
        .get_layer(layer_id)
        .unwrap()
        .get_mask(&mid)
        .unwrap()
        .path
        .value
        .points
        .len();
    state
        .append_mask_point(layer_id, &mid, Vec2::new(10.0, 20.0))
        .expect("append");
    state
        .move_mask_point_live(layer_id, &mid, 0, Vec2::new(-90.0, -90.0))
        .expect("move");
    state
        .move_mask_handle_live(layer_id, &mid, 0, false, Vec2::new(-70.0, -90.0))
        .expect("handle");
    state
        .cycle_mask_point_kind(layer_id, &mid, 0)
        .expect("kind");
    {
        let layer = state
            .active_composition()
            .unwrap()
            .get_layer(layer_id)
            .unwrap()
            .clone();
        let mask = layer.get_mask(&mid).unwrap();
        assert_eq!(mask.path.value.points.len(), before + 1);
        assert_eq!(mask.path.value.points[0].pos, Vec2::new(-90.0, -90.0));
    }
    state.delete_mask_point(layer_id, &mid, 0).expect("delete");
    assert_eq!(
        state
            .active_composition()
            .unwrap()
            .get_layer(layer_id)
            .unwrap()
            .get_mask(&mid)
            .unwrap()
            .path
            .value
            .points
            .len(),
        before
    );

    // Path keyframes morph (same topology interpolates point-wise).
    state.seek(0.0);
    assert!(state
        .toggle_mask_path_keyframe_at_current_time(layer_id, &mid)
        .expect("key"));
    state.seek(1.0);
    state
        .move_mask_point_live(layer_id, &mid, 0, Vec2::new(0.0, 0.0))
        .expect("move at t=1");
    // Mid-way evaluation morphs node 0 between (100,-100) and (0,0).
    state.seek(0.5);
    let eval = state.evaluate_current_frame().unwrap();
    let eval_layer = eval.get_layer(layer_id).unwrap();
    let emask = eval_layer.masks.iter().find(|m| m.id == mid).unwrap();
    assert_eq!(emask.path.points.len(), 4);
    let mid_pos = emask.path.points[0].pos;
    assert!(
        (mid_pos.x - 50.0).abs() < 2.0 && (mid_pos.y + 50.0).abs() < 2.0,
        "{mid_pos:?}"
    );
    // Topology change holds instead of morphing: 5 static nodes vs 4-pt
    // keys evaluate to the last key past its time.
    state
        .append_mask_point(layer_id, &mid, Vec2::new(300.0, 300.0))
        .expect("append2");
    state.seek(2.0);
    let eval2 = state.evaluate_current_frame().unwrap();
    let emask2 = eval2
        .get_layer(layer_id)
        .unwrap()
        .masks
        .iter()
        .find(|m| m.id == mid)
        .unwrap();
    assert_eq!(emask2.path.points.len(), 4);
    // Back at frame 0 the diamond is lit; seeking back finds keys.
    state.seek(0.0);
    assert!(state
        .active_composition()
        .unwrap()
        .get_layer(layer_id)
        .unwrap()
        .get_mask(&mid)
        .unwrap()
        .path
        .has_keyframe_at(&state.clock.timecode()));
    state.seek(2.0);
    assert!(state
        .seek_mask_path_keyframe(layer_id, &mid, -1)
        .expect("seek prev"));
    assert_eq!(state.clock.current_frame(), 30);

    // World-space pen point lands in layer-local coords.
    state.set_active_mask_edit(Some((layer_id.to_string(), mid.clone())));
    state
        .add_pen_point(Vec2::new(0.0, 0.0))
        .expect("pen to mask");
    assert_eq!(
        state
            .active_composition()
            .unwrap()
            .get_layer(layer_id)
            .unwrap()
            .get_mask(&mid)
            .unwrap()
            .path
            .value
            .points
            .len(),
        before + 2
    );

    // Cleanup.
    state
        .remove_layer_mask(layer_id, &mid)
        .expect("mask removed");
    assert!(!state
        .active_composition()
        .unwrap()
        .get_layer(layer_id)
        .unwrap()
        .has_masks());
    assert!(state.active_mask_edit.is_none());
}

#[test]
fn test_text_path_pen_and_clear() {
    use crate::state::EditorState;
    use project::{LayerSource, Vec2};

    let mut state = EditorState::new();
    // Badge layer is a solid; make a text layer instead via existing API.
    state.select_layer(Some("layer_badge".to_string()));
    // Pen on a text layer draws its baseline path.
    state.add_text_layer("Hello", None).expect("text layer");
    let tid = state.selected_layer_id.clone().unwrap();
    state.add_pen_point(Vec2::new(-50.0, 0.0)).expect("pen1");
    state.add_pen_point(Vec2::new(50.0, -20.0)).expect("pen2");
    let has_path = match &state
        .active_composition()
        .unwrap()
        .get_layer(&tid)
        .unwrap()
        .source
    {
        LayerSource::Text { text_path, .. } => text_path.as_ref().map(|p| p.points.len()),
        _ => None,
    };
    assert_eq!(has_path, Some(2));
    state.clear_text_path(&tid).expect("clear");
    assert!(matches!(
        &state
            .active_composition()
            .unwrap()
            .get_layer(&tid)
            .unwrap()
            .source,
        LayerSource::Text {
            text_path: None,
            ..
        }
    ));
}

#[test]
fn test_pen_draws_mask_by_default_on_non_shape_layer() {
    use crate::state::EditorState;
    use project::{LayerSource, Vec2};

    let mut state = EditorState::new();
    let layer_id = "layer_accent";
    assert!(matches!(
        state
            .active_composition()
            .unwrap()
            .get_layer(layer_id)
            .unwrap()
            .source,
        LayerSource::Solid { .. }
    ));

    // 1. First pen click on the solid layer creates a mask and adds vertex 1.
    let ret1 = state
        .pen_press_at(Vec2::new(10.0, 10.0), Some(layer_id.to_string()))
        .expect("point 1");
    assert_eq!(ret1, layer_id);
    assert!(state.active_mask_edit.is_some());
    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(layer_id).unwrap();
        assert_eq!(layer.masks.len(), 1);
        let mask = &layer.masks[0];
        assert_eq!(mask.path.value.points.len(), 1);
        assert!(!mask.path.value.closed);
    }

    // 2. Open / incomplete mask must NOT zero out the layer during rasterization.
    let eval = state.evaluate_current_frame().expect("evaluate");
    let eval_layer = eval.get_layer(layer_id).expect("layer evaluated");
    let (buf, _, _) = crate::raster::rasterize_layer(crate::raster::RasterizeLayerArgs {
        layer: eval_layer,
        base_w: 300.0,
        base_h: 300.0,
        out_w: 100,
        out_h: 100,
        comp_w: 1920.0,
        comp_h: 1080.0,
        backdrop: project::Color::BLACK,
        backdrop_buf: None,
        time_s: 0.0,
        frame: 0,
        playing: false,
        duration_s: 5.0,
        assets: &std::collections::HashMap::new(),
        stack: None,
    });
    let has_visible_pixels = buf.px.iter().any(|p| p.a > 0.5);
    assert!(
        has_visible_pixels,
        "Layer must remain visible while mask is being drawn"
    );

    // 3. Second and third pen clicks append vertices point by point to the active mask.
    state
        .pen_press_at(Vec2::new(50.0, 10.0), None)
        .expect("point 2");
    state
        .pen_press_at(Vec2::new(50.0, 50.0), None)
        .expect("point 3");
    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(layer_id).unwrap();
        let mask = &layer.masks[0];
        assert_eq!(mask.path.value.points.len(), 3);
        assert!(!mask.path.value.closed);
    }

    // 4. Fourth click near point 1 closes the mask and ends active mask edit.
    state
        .pen_press_at(Vec2::new(12.0, 11.0), None)
        .expect("point 4 close");
    assert!(state.active_mask_edit.is_none());
    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(layer_id).unwrap();
        let mask = &layer.masks[0];
        assert!(
            mask.path.value.closed,
            "Mask must be closed when clicking near first vertex"
        );
    }
}

#[test]
fn test_layer_drag_reorder() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    let before: Vec<String> = state
        .active_composition()
        .unwrap()
        .layers
        .iter()
        .map(|l| l.id.clone())
        .collect();
    assert!(before.len() >= 3);
    // Drag the top layer onto the bottom slot.
    let top = before[0].clone();
    let bottom_idx = before.len() - 1;
    state.move_layer_to(&top, bottom_idx).expect("reorder");
    let after: Vec<String> = state
        .active_composition()
        .unwrap()
        .layers
        .iter()
        .map(|l| l.id.clone())
        .collect();
    assert_eq!(after[bottom_idx], top);
    // No-op reorder pushes no undo step: one undo after [real + noop]
    // must restore the original order exactly.
    state.move_layer_to(&top, bottom_idx).expect("noop");
    assert!(state.undo());
    let restored: Vec<String> = state
        .active_composition()
        .unwrap()
        .layers
        .iter()
        .map(|l| l.id.clone())
        .collect();
    assert_eq!(restored, before);
}

#[test]
fn test_editor_tools_switching_and_layer_creation() {
    use crate::state::{EditorState, EditorTool};
    use project::{LayerSource, ShapeType, Vec2};

    let mut state = EditorState::new();
    assert_eq!(state.active_tool, EditorTool::Move);

    // Tool switching
    state.set_tool(EditorTool::Hand);
    assert_eq!(state.active_tool, EditorTool::Hand);
    state.set_tool(EditorTool::Rotate);
    assert_eq!(state.active_tool, EditorTool::Rotate);
    state.set_tool(EditorTool::Pen);
    assert_eq!(state.active_tool, EditorTool::Pen);
    state.set_tool(EditorTool::Text);
    assert_eq!(state.active_tool, EditorTool::Text);
    state.set_tool(EditorTool::ShapeRect);
    assert_eq!(state.active_tool, EditorTool::ShapeRect);

    // Cycle shape tool through the 5-variant group.
    state.cycle_shape_tool();
    assert_eq!(state.active_tool, EditorTool::ShapeEllipse);
    state.cycle_shape_tool();
    assert_eq!(state.active_tool, EditorTool::ShapeTriangle);
    state.cycle_shape_tool();
    assert_eq!(state.active_tool, EditorTool::ShapePolygon);
    state.cycle_shape_tool();
    assert_eq!(state.active_tool, EditorTool::ShapeStar);
    state.cycle_shape_tool();
    assert_eq!(state.active_tool, EditorTool::ShapeRect);
    // Group helpers stay generic.
    assert_eq!(EditorTool::SHAPE_TOOLS.len(), 5);
    assert!(EditorTool::ShapeStar.is_shape_tool());
    assert!(!EditorTool::Pen.is_shape_tool());
    assert_eq!(EditorTool::Pen.group_next(), EditorTool::Pen);

    // Add Text layer
    let text_id = state.add_text_layer("Motion Effect Title", None).unwrap();
    {
        let comp = state.active_composition().unwrap();
        let text_layer = comp.get_layer(&text_id).unwrap();
        assert!(
            matches!(&text_layer.source, LayerSource::Text { text, .. } if text.value == "Motion Effect Title")
        );
    }

    // Add Rectangle shape layer
    let rect_id = state.add_rectangle_shape_layer(400.0, 250.0, None).unwrap();
    {
        let comp = state.active_composition().unwrap();
        let rect_layer = comp.get_layer(&rect_id).unwrap();
        assert!(
            matches!(&rect_layer.source, LayerSource::Shape { shape_type: ShapeType::Rectangle { width, height, .. } } if width.value == 400.0 && height.value == 250.0)
        );
    }

    // Add Ellipse shape layer
    let ellipse_id = state.add_ellipse_shape_layer(120.0, 120.0, None).unwrap();
    {
        let comp = state.active_composition().unwrap();
        let ellipse_layer = comp.get_layer(&ellipse_id).unwrap();
        assert!(
            matches!(&ellipse_layer.source, LayerSource::Shape { shape_type: ShapeType::Ellipse { radius_x, radius_y, .. } } if radius_x.value == 120.0 && radius_y.value == 120.0)
        );
    }

    // Add Path shape layers (triangle/polygon/star tools share one builder).
    for (name, path) in [
        ("Triangle Shape", project::Path::triangle(0.0, 0.0, 100.0)),
        ("Polygon Shape", project::Path::polygon(0.0, 0.0, 100.0, 6)),
        ("Star Shape", project::Path::star(0.0, 0.0, 100.0, 50.0, 5)),
    ] {
        let pid = state.add_path_shape_layer(name, path, None).unwrap();
        let comp = state.active_composition().unwrap();
        let player = comp.get_layer(&pid).unwrap();
        assert!(
            matches!(&player.source, LayerSource::Shape { shape_type: ShapeType::Path { path_data, .. } }
                    if project::Path::from_svg(path_data).points.len() >= 3),
            "{name} must store a closed polygon path"
        );
        assert_eq!(player.name.as_str(), name);
    }

    // Add Pen point -> new path layer
    state.selected_layer_id = None;
    let path_id = state.add_pen_point(Vec2::new(50.0, 75.0)).unwrap();
    {
        let comp = state.active_composition().unwrap();
        let path_layer = comp.get_layer(&path_id).unwrap();
        assert!(
            matches!(&path_layer.source, LayerSource::Shape { shape_type: ShapeType::Path { path_data, .. } } if path_data.contains("M 50.0 75.0"))
        );
    }

    // Append next vertex to path layer
    state.selected_layer_id = Some(path_id.clone());
    let same_id = state.add_pen_point(Vec2::new(150.0, 200.0)).unwrap();
    assert_eq!(same_id, path_id);
    {
        let comp = state.active_composition().unwrap();
        let path_layer = comp.get_layer(&path_id).unwrap();
        assert!(
            matches!(&path_layer.source, LayerSource::Shape { shape_type: ShapeType::Path { path_data, .. } } if path_data.contains("L 150.0 200.0"))
        );
    }
}

#[test]
fn test_layer_duplication_and_reset_transform() {
    use crate::state::EditorState;
    use project::{EffectType, Vec2};

    let mut state = EditorState::new();
    let orig_id = "layer_accent";

    // 1. Duplicate layer
    let dup_id = state.duplicate_layer(orig_id).unwrap();
    assert_ne!(dup_id, orig_id);
    {
        let comp = state.active_composition().unwrap();
        let dup_layer = comp.get_layer(&dup_id).unwrap();
        assert!(dup_layer.name.ends_with("Copy"));
    }

    // 2. Modify transform and reset
    state.nudge_layer_position(&dup_id, 100.0, 50.0);
    state.nudge_layer_rotation(&dup_id, 45.0);
    state.reset_layer_transform(&dup_id);
    {
        let comp = state.active_composition().unwrap();
        let dup_layer = comp.get_layer(&dup_id).unwrap();
        assert_eq!(dup_layer.transform.position.value, Vec2::ZERO);
        assert_eq!(
            dup_layer.transform.anchor_point.value,
            Vec2::new(150.0, 150.0)
        );
        assert_eq!(dup_layer.transform.rotation.value, 0.0);
        assert_eq!(dup_layer.opacity.value, 100.0);
    }

    // 3. Duplicate effect
    state.select_layer(Some(dup_id.clone()));
    let fx_id = state
        .add_effect_to_selected_layer(EffectType::gaussian_blur(20.0))
        .unwrap();
    let dup_fx_id = state.duplicate_layer_effect(&dup_id, &fx_id).unwrap();
    assert_ne!(fx_id, dup_fx_id);
    {
        let comp = state.active_composition().unwrap();
        let dup_layer = comp.get_layer(&dup_id).unwrap();
        assert_eq!(dup_layer.effects.len(), 2);
        assert!(dup_layer.effects[1].name.ends_with("Copy"));
    }

    // 4. Add keyframe to all transforms at playhead
    state.add_keyframe_to_all_transforms_at_playhead(&dup_id);
    {
        let comp = state.active_composition().unwrap();
        let dup_layer = comp.get_layer(&dup_id).unwrap();
        assert!(dup_layer.transform.position.is_animated());
        assert_eq!(dup_layer.transform.position.keyframe_count(), 1);
        assert!(dup_layer.transform.scale.is_animated());
        assert_eq!(dup_layer.transform.scale.keyframe_count(), 1);
        assert!(dup_layer.transform.rotation.is_animated());
        assert_eq!(dup_layer.transform.rotation.keyframe_count(), 1);
        assert!(dup_layer.transform.anchor_point.is_animated());
        assert_eq!(dup_layer.transform.anchor_point.keyframe_count(), 1);
        assert!(dup_layer.opacity.is_animated());
        assert_eq!(dup_layer.opacity.keyframe_count(), 1);
    }
}

#[gpui_kit::test]
fn test_blend_mode_dropdown_and_context_menus(cx: &mut TestAppContext) {
    use crate::panels::{ContextMenuTarget, TimelinePanel};
    use project::BlendMode;

    cx.update(gpui_kit::init);
    let state_entity = cx.new(|_| crate::state::EditorState::new());
    let timeline_panel = cx.new(|cx| TimelinePanel::new(state_entity, cx));

    // BlendMode::ALL carries distinct labels for the Combobox options.
    let mut labels: Vec<&str> = BlendMode::ALL.iter().map(|m| m.as_str()).collect();
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(labels.len(), BlendMode::ALL.len());

    // Context menu open/close
    timeline_panel.read_with(cx, |p, _| {
        assert!(p.context_menu.is_none());
    });
    timeline_panel.update(cx, |p, _| {
        p.open_context_menu(
            ContextMenuTarget::Layer("layer_accent".to_string()),
            gpui::point(gpui::px(10.), gpui::px(10.)),
        );
    });
    timeline_panel.read_with(cx, |p, _| {
            assert!(matches!(p.context_menu.as_ref().map(|c| &c.target), Some(ContextMenuTarget::Layer(lid)) if lid == "layer_accent"));
        });
    timeline_panel.update(cx, |p, _| {
        p.close_context_menu();
    });
    timeline_panel.read_with(cx, |p, _| {
        assert!(p.context_menu.is_none());
    });
}

#[test]
fn test_layer_and_asset_clipboard_round_trip() {
    use crate::state::EditorState;

    let mut s = EditorState::new();
    // Empty clipboards refuse to paste; unknown ids refuse to copy.
    assert!(s.paste_copied_layer().is_err());
    assert!(s.paste_copied_asset().is_err());
    assert!(s.copy_layer("missing").is_err());
    assert!(s.copy_asset("missing").is_err());

    // Layer copy/paste: fresh id, "Copy" name, repeatable.
    s.copy_layer("layer_accent").unwrap();
    let n0 = s.active_composition().unwrap().layers.len();
    let nid = s.paste_copied_layer().unwrap();
    assert_ne!(nid, "layer_accent");
    {
        let comp = s.active_composition().unwrap();
        assert_eq!(comp.layers.len(), n0 + 1);
        assert!(comp.get_layer(&nid).unwrap().name.ends_with("Copy"));
    }
    s.paste_copied_layer().unwrap();
    assert_eq!(s.active_composition().unwrap().layers.len(), n0 + 2);

    // Asset copy/paste: pastes the copied asset as a new layer.
    let aid = "clip_asset";
    s.project_mut()
        .add_asset(project::Asset::from_path(aid, "Clip", "/tmp/clip.png"))
        .unwrap();
    s.copy_asset(aid).unwrap();
    let n1 = s.active_composition().unwrap().layers.len();
    s.paste_copied_asset().unwrap();
    assert_eq!(s.active_composition().unwrap().layers.len(), n1 + 1);
}

#[gpui_kit::test]
fn test_layer_context_menu_copy_paste_add_mask(cx: &mut TestAppContext) {
    // Timeline layer menu: Copy -> Paste duplicates, Add Mask adds one.
    use crate::panels::ContextMenuTarget;
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    let open_layer_menu = |app_view: &gpui_kit::Entity<AppView>, cx: &mut TestAppContext| {
        app_view.update(cx, |view, cx| {
            view.panels().timeline.update(cx, |p, _| {
                p.open_context_menu(
                    ContextMenuTarget::Layer("layer_accent".to_string()),
                    gpui::point(gpui::px(150.), gpui::px(150.)),
                );
            });
        });
    };
    let n0 = app_view.read_with(cx, |view, cx| {
        view.state()
            .read(cx)
            .active_composition()
            .unwrap()
            .layers
            .len()
    });
    open_layer_menu(&app_view, cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("timeline_ctx_copy_layer").visible());
        window.click("timeline_ctx_copy_layer", cx);
    })
    .expect("update_window failed");
    assert!(app_view.read_with(cx, |view, cx| view
        .state()
        .read(cx)
        .layer_clipboard
        .is_some()));
    open_layer_menu(&app_view, cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("timeline_ctx_paste_layer").visible());
        window.click("timeline_ctx_paste_layer", cx);
    })
    .expect("update_window failed");
    assert!(app_view.read_with(cx, |view, cx| {
        view.state()
            .read(cx)
            .active_composition()
            .unwrap()
            .layers
            .len()
            == n0 + 1
    }));
    open_layer_menu(&app_view, cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("timeline_ctx_add_mask").visible());
        window.click("timeline_ctx_add_mask", cx);
    })
    .expect("update_window failed");
    assert!(app_view.read_with(cx, |view, cx| {
        view.state()
            .read(cx)
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .masks
            .len()
            == 1
    }));

    // Project asset menu: Copy -> Paste adds the asset as a layer.
    let aid = "menu_asset";
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            let _ = s.project_mut().add_asset(project::Asset::from_path(
                aid,
                "Menu Clip",
                "/tmp/menu.png",
            ));
        });
    });
    let open_asset_menu = |app_view: &gpui_kit::Entity<AppView>, cx: &mut TestAppContext| {
        app_view.update(cx, |view, cx| {
            view.panels().project.update(cx, |p, _| {
                p.open_context_menu(
                    crate::panels::ProjectContextMenuTarget::Asset(aid.to_string()),
                    gpui::point(gpui::px(50.), gpui::px(50.)),
                );
            });
        });
    };
    open_asset_menu(&app_view, cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("proj_ctx_copy_asset").visible());
        window.click("proj_ctx_copy_asset", cx);
    })
    .expect("update_window failed");
    assert!(app_view.read_with(cx, |view, cx| view
        .state()
        .read(cx)
        .asset_clipboard
        .is_some()));
    let n1 = app_view.read_with(cx, |view, cx| {
        view.state()
            .read(cx)
            .active_composition()
            .unwrap()
            .layers
            .len()
    });
    open_asset_menu(&app_view, cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("proj_ctx_paste_asset").visible());
        window.click("proj_ctx_paste_asset", cx);
    })
    .expect("update_window failed");
    assert!(app_view.read_with(cx, |view, cx| {
        view.state()
            .read(cx)
            .active_composition()
            .unwrap()
            .layers
            .len()
            == n1 + 1
    }));
}

#[gpui_kit::test]
fn test_two_value_context_menu_binds_whole_axes(cx: &mut TestAppContext) {
    // Right-clicking one axis of a two-value Property (e.g. the X value
    // of Position) must offer a whole-value binding that fans both axes.
    use crate::panels::ContextMenuTarget;
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    app_view.update(cx, |view, cx| {
        view.panels().timeline.update(cx, |p, _| {
            p.open_context_menu(
                ContextMenuTarget::Property {
                    layer_id: "layer_accent".to_string(),
                    prop_path: "transform.position.x",
                },
                gpui::point(gpui::px(150.), gpui::px(150.)),
            );
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window
            .find("timeline_ctx_modifier_graph_both_transform.position.x")
            .visible());
        window.click("timeline_ctx_modifier_graph_both_transform.position.x", cx);
    })
    .expect("update_window failed");
    assert!(app_view.read_with(cx, |view, cx| {
        view.state()
            .read(cx)
            .get_layer_modifier_graph("layer_accent", "transform.position")
            .is_some()
    }));
}

#[gpui_kit::test]
fn test_mask_mode_combobox_sets_mode_and_resyncs(cx: &mut TestAppContext) {
    // Mask mode Comboboxes (properties card + timeline row): picking
    // Subtract commits to the model and both pickers agree afterwards.
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1440.), px(1200.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    let mid = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            s.select_layer(Some("layer_accent".to_string()));
            s.add_mask_to_layer("layer_accent").unwrap()
        })
    });
    // Reveal the timeline layer twirl-down + masks group.
    app_view.update(cx, |view, cx| {
        view.panels().timeline.update(cx, |this, cx| {
            this.set_layer_expanded("layer_accent", true);
            this.set_group_expanded("layer_accent:masks", true);
            cx.notify();
        });
    });
    let mask_trigger = SharedString::from(format!("mask_mode_{mid}"));
    let tl_trigger = SharedString::from(format!("tl_mask_mode_layer_accent_{mid}"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(mask_trigger.clone()).visible());
        assert!(window.find(tl_trigger.clone()).visible());
        // Mode: Add -> Subtract (second option).
        window.click(mask_trigger.clone(), cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    assert!(app_view.read_with(cx, |view, cx| {
        view.state()
            .read(cx)
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .get_mask(&mid)
            .unwrap()
            .mode
            == project::MaskMode::Subtract
    }));
    // The timeline picker re-synced to the same pick.
    assert_eq!(
        app_view.read_with(cx, |view, cx| {
            view.panels()
                .timeline
                .read(cx)
                .tl_combos
                .get(&format!("tl_maskmode_layer_accent_{mid}"))
                .and_then(|cb| cb.read(cx).selected_value().map(|v| v.to_string()))
        }),
        Some("Subtract".to_string())
    );
}

#[gpui_kit::test]
fn test_masked_layer_shell_presents_content(cx: &mut TestAppContext) {
    // Viewport shell path for a masked layer: the raster cache entry
    // must exist, hold ink, and average to the layer color (no black
    // wipe), and the shell must present an image.
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    let lid = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            let lid = s
                .add_solid_layer(
                    "Masked Solid",
                    project::Color::from_rgb_u8(200, 100, 50),
                    400,
                    400,
                )
                .unwrap();
            s.select_layer(Some(lid.clone()));
            let _ = s.add_mask_path_to_layer(
                &lid,
                "M",
                project::Path::rectangle(50.0, 50.0, 300.0, 300.0),
            );
            cx.notify();
            lid
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window
            .find(SharedString::from(format!("canvas_layer_{lid}")))
            .visible());
    })
    .expect("update_window failed");
    let entry = app_view.read_with(cx, |view, cx| {
        view.panels()
            .viewer
            .read(cx)
            .raster_cache
            .get(&lid)
            .cloned()
    });
    let entry = entry.expect("raster cache entry for masked layer");
    let ink = entry
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|c| c[3] > 10)
        .count();
    assert!(ink > 1000, "masked shell must hold visible ink, got {ink}");
    // Average trends toward the solid color, not black.
    assert!(
        entry.avg.r > 0.4 && entry.avg.g > 0.15,
        "masked average {:?}",
        entry.avg
    );
}

#[test]
fn test_layer_source_properties_inspection_and_mutation() {
    use crate::state::EditorState;
    use project::{Color, LayerSource, ShapeType};

    let mut state = EditorState::new();

    // 1. Solid layer source mutation
    let _ = state.nudge_layer_solid_color("layer_bg", 0.1, 0.0, -0.1);
    let layer_bg = state
        .active_composition()
        .unwrap()
        .get_layer("layer_bg")
        .unwrap()
        .clone();
    if let LayerSource::Solid {
        color,
        width,
        height,
        ..
    } = layer_bg.source
    {
        assert!(color.r > 0.05);
        assert_eq!(width, 1920);
        assert_eq!(height, 1080);
    } else {
        panic!("Expected solid layer");
    }

    let _ = state.set_layer_solid_dimensions("layer_bg", 1280, 720);
    let layer_bg = state
        .active_composition()
        .unwrap()
        .get_layer("layer_bg")
        .unwrap()
        .clone();
    if let LayerSource::Solid { width, height, .. } = layer_bg.source {
        assert_eq!(width, 1280);
        assert_eq!(height, 720);
    }

    let _ = state.set_layer_solid_color("layer_bg", Color::from_hex("#FF0000").unwrap());
    let layer_bg = state
        .active_composition()
        .unwrap()
        .get_layer("layer_bg")
        .unwrap()
        .clone();
    if let LayerSource::Solid { color, .. } = layer_bg.source {
        assert!((color.r - 1.0).abs() < 0.01);
        assert!((color.g - 0.0).abs() < 0.01);
        assert!((color.b - 0.0).abs() < 0.01);
    }

    // 2. Text layer source mutation
    let text_id = state.add_text_layer("Initial Text", None).unwrap();
    let _ = state.set_layer_text(&text_id, "Antigravity Studio");
    let _ = state.set_layer_font_size(&text_id, 48.0);
    let _ = state.nudge_layer_font_size(&text_id, 4.0);
    let layer_title = state
        .active_composition()
        .unwrap()
        .get_layer(&text_id)
        .unwrap()
        .clone();
    if let LayerSource::Text {
        text, font_size, ..
    } = layer_title.source
    {
        assert_eq!(text.value, "Antigravity Studio");
        assert!((font_size.value - 52.0).abs() < 0.01);
    } else {
        panic!("Expected text layer");
    }

    // 3. Shape layer source mutation
    let shape_id = state.add_rectangle_shape_layer(200.0, 100.0, None).unwrap();
    let _ = state.set_layer_rect_dimensions(&shape_id, 250.0, 150.0, 12.0);
    let layer_shape = state
        .active_composition()
        .unwrap()
        .get_layer(&shape_id)
        .unwrap()
        .clone();
    if let LayerSource::Shape {
        shape_type:
            ShapeType::Rectangle {
                width,
                height,
                corner_radius,
                ..
            },
    } = layer_shape.source
    {
        assert!((width.value - 250.0).abs() < 0.01);
        assert!((height.value - 150.0).abs() < 0.01);
        assert!((corner_radius.value - 12.0).abs() < 0.01);
    } else {
        panic!("Expected rectangle shape layer");
    }

    let _ = state.nudge_layer_rect_dimensions(&shape_id, 20.0, -10.0, 2.0);
    let layer_shape = state
        .active_composition()
        .unwrap()
        .get_layer(&shape_id)
        .unwrap()
        .clone();
    if let LayerSource::Shape {
        shape_type:
            ShapeType::Rectangle {
                width,
                height,
                corner_radius,
                ..
            },
    } = layer_shape.source
    {
        assert!((width.value - 270.0).abs() < 0.01);
        assert!((height.value - 140.0).abs() < 0.01);
        assert!((corner_radius.value - 14.0).abs() < 0.01);
    } else {
        panic!("Expected rectangle shape layer");
    }
}

#[test]
fn test_adjustment_layer_creation_evaluation_and_rendering() {
    use crate::state::EditorState;
    use project::{EffectType, LayerSource};

    let mut state = EditorState::new();
    let adj_id = state
        .add_adjustment_layer(Some("Global Grade"))
        .expect("created adjustment layer");

    let comp = state.active_composition().unwrap();
    let adj_layer = comp.get_layer(&adj_id).unwrap();
    assert_eq!(adj_layer.name, "Global Grade");
    assert!(matches!(adj_layer.source, LayerSource::Adjustment));

    // Add an effect to the adjustment layer
    state.select_layer(Some(adj_id.clone()));
    let _ = state.add_effect_to_selected_layer(EffectType::invert(100.0));

    // Evaluate frame
    let eval = state.evaluate_current_frame().expect("evaluation succeeds");
    let rendered_adj = eval
        .evaluated_layers
        .iter()
        .find(|l| l.id == adj_id)
        .expect("found rendered adjustment layer");
    assert!(rendered_adj.is_adjustment());
    assert_eq!(rendered_adj.effects.len(), 1);

    // After Effects semantics: a new adjustment layer lands on top and its
    // effects apply to every layer beneath it.
    let below_ids: Vec<String> = {
        let comp = state.active_composition().unwrap();
        assert_eq!(comp.layers.first().unwrap().id, adj_id);
        comp.layers.iter().skip(1).map(|l| l.id.clone()).collect()
    };
    // Badge starts at frame 15, so move the playhead where all layers are active.
    state.seek_frame(30);
    let eval = state.evaluate_current_frame().expect("evaluation succeeds");
    for layer in below_ids {
        let fx = eval.adjustment_effects_applying_to(&layer);
        assert_eq!(
            fx.len(),
            1,
            "layer {layer} should inherit the adjustment FX"
        );
        assert!(fx[0].enabled);
    }
    // Nothing applies to the adjustment layer itself.
    assert!(eval.adjustment_effects_applying_to(&adj_id).is_empty());
}

#[test]
fn test_new_layers_land_on_top_and_demo_bg_is_behind() {
    use crate::state::EditorState;
    use project::Color;

    let mut state = EditorState::new();

    // Starter comp: opaque background sits at the bottom of the stack.
    let comp = state.active_composition().unwrap();
    assert_eq!(comp.layers.last().unwrap().id, "layer_bg");

    // New solids go on top (After Effects convention), visible immediately.
    let top_id = state
        .add_solid_layer("Topper", Color::WHITE, 100, 100)
        .expect("added solid");
    let comp = state.active_composition().unwrap();
    assert_eq!(comp.layers.first().unwrap().id, top_id);

    // New text layers resolve to an installed system font, never a
    // hardcoded family that may be missing on this machine.
    let text_id = state.add_text_layer("Hi", None).expect("added text");
    assert!(!crate::state::default_font_family().is_empty());
    let resolved = crate::state::resolve_font_family("Definitely Not A Real Font 123");
    assert_eq!(resolved, crate::state::default_font_family());
    let comp = state.active_composition().unwrap();
    assert_eq!(comp.layers.first().unwrap().id, text_id);
}

#[test]
fn test_text_properties_font_presets_and_color() {
    use crate::state::EditorState;
    use project::{Color, LayerSource};

    let mut state = EditorState::new();
    let text_id = state
        .add_text_layer("Hello GPUI", None)
        .expect("created text layer");

    let comp = state.active_composition().unwrap();
    let l = comp.get_layer(&text_id).unwrap();
    assert!(matches!(&l.source, LayerSource::Text { text, .. } if text.value == "Hello GPUI"));

    // Mutate font family, size, color, and content
    let _ = state.set_layer_font_family(&text_id, "Courier New");
    let _ = state.set_layer_font_size(&text_id, 72.0);
    let _ = state.set_layer_text_color(&text_id, Color::rgba(0.2, 0.4, 0.8, 1.0));
    let _ = state.set_layer_text(&text_id, "After Effects in Rust");

    let comp = state.active_composition().unwrap();
    let l = comp.get_layer(&text_id).unwrap();
    if let LayerSource::Text {
        text,
        font_family,
        font_size,
        fill_color,
        ..
    } = &l.source
    {
        assert_eq!(text.value, "After Effects in Rust");
        assert_eq!(font_family, "Courier New");
        assert_eq!(font_size.value, 72.0);
        assert_eq!(fill_color.value, Color::rgba(0.2, 0.4, 0.8, 1.0));
    } else {
        panic!("Expected text layer source");
    }
}

#[gpui_kit::test]
fn test_move_tool_canvas_drag_moves_selected_layer(cx: &mut TestAppContext) {
    use gpui_kit::component::Root;
    use gpui_kit::point;
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_accent".to_string()));
            s.set_tool(crate::state::EditorTool::Move);
            cx.notify();
        });
    });
    let (before, anchor_before) = app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let fx = s.evaluate_current_frame().unwrap();
        let layer = fx.get_layer("layer_accent").unwrap();
        (layer.transform.position, layer.transform.anchor_point)
    });
    let mut bounds_before = None;
    let mut bounds_after = None;
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // The layer center is exactly where the pivot diamond sits: with
        // the Move tool the pivot must not swallow the drag.
        let bounds = window.find("canvas_layer_layer_accent").bounds();
        bounds_before = Some(bounds);
        let from = bounds.center();
        window.drag(from, from + point(px(80.0), px(0.0)), cx);
        window.render_frame(cx);
        bounds_after = Some(window.find("canvas_layer_layer_accent").bounds());
    })
    .expect("update_window failed");
    let (after, anchor_after) = app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let fx = s.evaluate_current_frame().unwrap();
        let layer = fx.get_layer("layer_accent").unwrap();
        (layer.transform.position, layer.transform.anchor_point)
    });
    assert!(
        (after.x - before.x).abs() > 5.0,
        "Move drag must move the layer: before={before:?} after={after:?}"
    );
    assert!(
        (anchor_after.x - anchor_before.x).abs() < 0.01
            && (anchor_after.y - anchor_before.y).abs() < 0.01,
        "Move drag must not pan the pivot: {anchor_before:?} -> {anchor_after:?}"
    );
    let (b0, b1) = (bounds_before.unwrap(), bounds_after.unwrap());
    assert!(
        (b1.center().x - b0.center().x).abs() > px(5.0),
        "rendered layer bounds must follow the Move drag: {b0:?} -> {b1:?}"
    );
}

#[gpui_kit::test]
fn test_alt_pivot_drag_moves_anchor_once_and_keeps_pixels_fixed(cx: &mut TestAppContext) {
    use gpui_kit::component::Root;
    use gpui_kit::point;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    };

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_accent".to_string()));
            s.set_tool(crate::state::EditorTool::Move);
            cx.notify();
        });
    });
    let (anchor_before, corner_before) = app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let fx = s.evaluate_current_frame().unwrap();
        let layer = fx.get_layer("layer_accent").unwrap();
        let anchor = layer.transform.anchor_point;
        (anchor, layer.local_to_world_point(project::Vec2::ZERO))
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let from = window.find("gizmo_anchor_layer_accent").bounds().center();
        let to = from + point(px(80.0), px(0.0));
        let modifiers = Modifiers {
            alt: true,
            ..Default::default()
        };
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        for step in 1..=8 {
            let fraction = step as f32 / 8.0;
            window.dispatch_event(
                MouseMoveEvent {
                    position: point(
                        from.x + (to.x - from.x) * fraction,
                        from.y + (to.y - from.y) * fraction,
                    ),
                    pressed_button: Some(MouseButton::Left),
                    modifiers,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        }
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: to,
                modifiers,
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    })
    .expect("update_window failed");
    let (anchor_after, corner_after) = app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let fx = s.evaluate_current_frame().unwrap();
        let layer = fx.get_layer("layer_accent").unwrap();
        let anchor = layer.transform.anchor_point;
        (anchor, layer.local_to_world_point(project::Vec2::ZERO))
    });
    let moved = (anchor_after - anchor_before).length();
    // One 80px drag must move the pivot once (the old additive math
    // re-applied the total every move and overshot by orders of magnitude).
    assert!(
        moved > 5.0 && moved < 400.0,
        "pivot drag must apply one delta: {anchor_before:?} -> {anchor_after:?}"
    );
    assert!(
        (corner_after - corner_before).length() < 1.0,
        "pan-behind must keep rendered pixels fixed: {corner_before:?} -> {corner_after:?}"
    );
}

#[gpui_kit::test]
fn test_transform_3d_rows_fold_behind_disclosure(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            let rid = s
                .add_rectangle_shape_layer(200.0, 100.0, None)
                .expect("rect");
            s.select_layer(Some(rid));
            cx.notify();
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        for _ in 0..12 {
            window.scroll(
                "properties_inspector",
                gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-300.))),
                cx,
            );
            window.render_frame(cx);
            if window
                .try_find("transform_3d_toggle")
                .map(|e| e.visible())
                .unwrap_or(false)
            {
                break;
            }
        }
        assert!(window.find("transform_3d_toggle").visible());
        assert!(window.try_find("prop_pos_z").is_none());
        window.click("transform_3d_toggle", cx);
        window.render_frame(cx);
        for _ in 0..12 {
            if window
                .try_find("prop_rotation_y")
                .map(|e| e.visible())
                .unwrap_or(false)
            {
                break;
            }
            window.scroll(
                "properties_inspector",
                gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-200.))),
                cx,
            );
            window.render_frame(cx);
        }
        assert!(window.find("prop_pos_z").visible());
        assert!(window.find("prop_rotation_x").visible());
        assert!(window.find("prop_rotation_y").visible());
    })
    .expect("update_window failed");
}
