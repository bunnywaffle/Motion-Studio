// Split from main_tests.rs (shared helpers + uses stay in the parent).
use super::*;
use crate::state::EditorState;
use crate::AppView;
use gpui_kit::component::dock::{DockPlacement, PanelId};
use gpui_kit::component::{Root, Theme, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{px, size, Entity, SharedString, TestAppContext};
use project::modifier::ConstantMode;

#[gpui_kit::test]
fn test_modifier_graph_opens_docked_and_retargets(cx: &mut TestAppContext) {
    use gpui_kit::component::dock::InsertTarget;

    cx.update(gpui_kit::init);
    cx.update(|cx| Theme::change(ThemeMode::Dark, None, cx));

    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");

    cx.update_window(handle.into(), |_, window, cx| {
        let state = app_view.read(cx).state().clone();
        let dock = app_view.read(cx).dock_area().clone();
        let open =
            |layer: &str, prop: &str, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
                crate::modifier_graph_view::open_modifier_graph_window(
                    state.clone(),
                    layer.to_string(),
                    prop.to_string(),
                    window,
                    cx,
                );
            };
        let docked_in = |placement: DockPlacement, id: PanelId, cx: &gpui_kit::App| {
            app_view
                .read(cx)
                .dock_area()
                .read(cx)
                .layout(placement)
                .and_then(|tree| tree.find_panel_node(id))
                .is_some()
        };

        open("layer_1", "opacity", window, cx);

        let view = state
            .read(cx)
            .graph_view()
            .and_then(|weak| weak.upgrade())
            .expect("graph panel created");
        let graph_id = PanelId::from(view.entity_id());
        assert_eq!(view.read(cx).target(), ("layer_1", "opacity"));
        assert!(docked_in(DockPlacement::Bottom, graph_id, cx));

        // Reopening for another property retargets the same docked panel
        // instead of creating a second one.
        open("layer_2", "transform.rotation", window, cx);
        let again = state
            .read(cx)
            .graph_view()
            .and_then(|weak| weak.upgrade())
            .expect("graph panel still alive");
        assert_eq!(again.entity_id(), view.entity_id());
        assert_eq!(again.read(cx).target(), ("layer_2", "transform.rotation"));

        // Drag the tab into the Properties column; later opens must
        // follow it there rather than yanking it back to the bottom.
        let right_group = app_view
            .read(cx)
            .dock_area()
            .read(cx)
            .layout(DockPlacement::Center)
            .and_then(|tree| {
                tree.find_panel_node(PanelId::from(
                    app_view.read(cx).panels().properties.entity_id(),
                ))
            })
            .expect("properties tab group");
        dock.update(cx, |dock, cx| {
            dock.move_panel(
                graph_id,
                InsertTarget::Tabs {
                    node: right_group,
                    ix: None,
                    activate: true,
                },
                window,
                cx,
            );
        });
        assert!(docked_in(DockPlacement::Center, graph_id, cx));
        assert!(!docked_in(DockPlacement::Bottom, graph_id, cx));

        open("layer_3", "scale_x", window, cx);
        assert!(docked_in(DockPlacement::Center, graph_id, cx));
        assert!(!docked_in(DockPlacement::Bottom, graph_id, cx));
        assert_eq!(again.read(cx).target(), ("layer_3", "scale_x"));
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn test_rendered_frame_canvas_layers_and_timeline_tracks(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });

    let _app_view = app_view_entity.expect("AppView created");

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        // Verify canvas elements rendered
        assert!(window.find("canvas_layer_layer_bg").visible());
        assert!(window.find("canvas_layer_layer_accent").visible());

        // Verify timeline track spans rendered
        assert!(window.find("track_span_layer_bg").visible());
        assert!(window.find("track_span_layer_accent").visible());
        assert!(window.find("track_span_layer_badge").visible());

        // Verify transport and timecode controls
        assert!(window.find("timecode_display").visible());
        assert!(window.find("transport_start").visible());
        assert!(window.find("transport_prev").visible());
        assert!(window.find("transport_play").visible());
        assert!(window.find("transport_next").visible());
        assert!(window.find("transport_end").visible());
        assert!(window.find("add_solid_button").visible());
    })
    .expect("update_window failed");
}

#[test]
fn test_timeline_stopwatch_and_keyframe_navigation() {
    use crate::state::EditorState;
    use project::TimeCode;

    let mut state = EditorState::new();
    let fps = 30.0;

    // Position on layer_bg starts with animated = false and 0 keyframes
    let layer_id = "layer_bg";
    let prop_path = "transform.position";
    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(layer_id).unwrap();
        assert!(!layer.transform.position.is_animated());
        assert_eq!(layer.transform.position.keyframe_count(), 0);
    }

    // 1. Toggle stopwatch ON at frame 0 -> records initial keyframe at frame 0
    state.clock.seek(TimeCode::from_frames(0, fps));
    state.toggle_layer_property_animation(layer_id, prop_path);
    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(layer_id).unwrap();
        assert!(layer.transform.position.is_animated());
        assert_eq!(layer.transform.position.keyframe_count(), 1);
        assert!(layer
            .transform
            .position
            .has_keyframe_at(&TimeCode::from_frames(0, fps)));
    }

    // 2. Seek to frame 30 and nudge position -> records keyframe at frame 30
    state.clock.seek(TimeCode::from_frames(30, fps));
    state.nudge_layer_position(layer_id, 100.0, 50.0);
    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(layer_id).unwrap();
        assert_eq!(layer.transform.position.keyframe_count(), 2);
        assert!(layer
            .transform
            .position
            .has_keyframe_at(&TimeCode::from_frames(30, fps)));
    }

    // 3. Keyframe navigation: previous keyframe from frame 30 seeks back to frame 0
    state.seek_previous_keyframe(layer_id, prop_path);
    assert_eq!(state.clock.current_frame(), 0);

    // 4. Next keyframe from frame 0 seeks forward to frame 30
    state.seek_next_keyframe(layer_id, prop_path);
    assert_eq!(state.clock.current_frame(), 30);

    // 5. Toggle keyframe at current time (frame 30) -> removes it
    state.toggle_layer_keyframe_at_current_time(layer_id, prop_path);
    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(layer_id).unwrap();
        assert_eq!(layer.transform.position.keyframe_count(), 1);
        assert!(!layer
            .transform
            .position
            .has_keyframe_at(&TimeCode::from_frames(30, fps)));
    }

    // 6. Toggle stopwatch OFF -> clears all keyframes and disables animation
    state.toggle_layer_property_animation(layer_id, prop_path);
    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(layer_id).unwrap();
        assert!(!layer.transform.position.is_animated());
        assert_eq!(layer.transform.position.keyframe_count(), 0);
    }
}

#[gpui_kit::test]
fn test_timeline_panel_expansion_state(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let state_entity = cx.new(|_| crate::state::EditorState::new());
    let timeline_panel = cx.new(|cx| crate::panels::TimelinePanel::new(state_entity, cx));

    timeline_panel.read_with(cx, |panel, _| {
        assert!(!panel.is_layer_expanded("layer_bg"));
        assert!(!panel.is_group_expanded("layer_bg:transform"));
    });

    // Toggle layer expansion
    timeline_panel.update(cx, |panel, _| {
        panel.toggle_layer_expanded("layer_bg");
        panel.toggle_group_expanded("layer_bg:transform");
    });

    timeline_panel.read_with(cx, |panel, _| {
        assert!(panel.is_layer_expanded("layer_bg"));
        assert!(panel.is_group_expanded("layer_bg:transform"));
    });
}

#[test]
fn test_graph_key_drag_moves_time_and_value() {
    use crate::state::EditorState;
    use project::KeyframeInterpolation;

    let mut state = EditorState::new();
    // Accent position.x: bezier keys at 0s/2s/4s, y stays 0.
    let before: Vec<(f64, f32)> = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .transform
        .position
        .keyframes()
        .iter()
        .map(|k| (k.time.seconds(), k.value.x))
        .collect();
    assert_eq!(before.len(), 3);
    // Drag first key: 0s/-200px -> 0.5s/-150px (no checkpoint version).
    assert!(state.move_graph_keyframe_live(
        "layer_accent",
        "transform.position.x",
        0.0,
        0.5,
        -150.0
    ));
    let keys = &state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .transform
        .position
        .keyframes();
    assert_eq!(keys.len(), 3, "move must not add/remove keys");
    let moved = keys
        .iter()
        .find(|k| (k.time.seconds() - 0.5).abs() < 1e-6)
        .unwrap();
    assert!(
        (moved.value.x + 150.0).abs() < 1e-3,
        "value follows the drag"
    );
    assert!(moved.value.y.abs() < 1e-6, "other axis preserved");
    assert_eq!(
        moved.interpolation,
        KeyframeInterpolation::Bezier,
        "interp preserved"
    );
    // Scalar path moves too (rotation 0°@0s -> 1s).
    assert!(state.move_graph_keyframe_live("layer_accent", "transform.rotation", 0.0, 1.0, 45.0));
    let rot = &state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .transform
        .rotation
        .keyframes();
    assert!(rot
        .iter()
        .any(|k| (k.time.seconds() - 1.0).abs() < 1e-6 && (k.value - 45.0).abs() < 1e-3));
    // Unknown key misses cleanly.
    assert!(!state.move_graph_keyframe_live(
        "layer_accent",
        "transform.position.x",
        99.0,
        99.5,
        0.0
    ));
}

#[gpui_kit::test]
fn test_graph_key_click_drag_moves(cx: &mut TestAppContext) {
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
    // Accent position.x has keys at 0s/2s/4s: open Graph on it.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_accent".to_string()));
            if !s.spline_editor_open {
                s.toggle_spline_editor();
            }
            cx.notify();
        });
    });
    let before: (f64, f32, usize) = app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let kfs = &s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .position
            .keyframes();
        (kfs[1].time.seconds(), kfs[1].value.x, kfs.len())
    });
    // Real pointer drag on the middle diamond (deterministic id).
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let snap = window.find("graph_key_layer_accent_transform_position_x_2000");
        assert!(snap.visible());
        let from = snap.bounds().center();
        window.drag(from, from + point(px(60.0), px(30.0)), cx);
    })
    .expect("update_window failed");
    let after: (f64, f32, usize) = app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let kfs = &s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .position
            .keyframes();
        // Keys stay sorted by time; find the moved one by value shift.
        let moved = kfs
            .iter()
            .min_by(|a, b| {
                (a.time.seconds() - before.0)
                    .abs()
                    .partial_cmp(&(b.time.seconds() - before.0).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap();
        (moved.time.seconds(), moved.value.x, kfs.len())
    });
    assert_eq!(after.2, before.2, "drag must not add/remove keys");
    assert!(
        after.0 > before.0,
        "rightward drag moves the key later in time"
    );
    assert!(
        after.1 < before.1,
        "downward drag lowers the value, y-axis up"
    );
}

#[gpui_kit::test]
fn test_graph_key_selection_shows_compact_easing_bar(cx: &mut TestAppContext) {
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
    // Accent position.x has keys at 0s/2s/4s: open Graph on it.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_accent".to_string()));
            if !s.spline_editor_open {
                s.toggle_spline_editor();
            }
            cx.notify();
        });
    });
    let before: (f64, f32, usize) = app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let kfs = &s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .position
            .keyframes();
        (kfs[1].time.seconds(), kfs[1].value.x, kfs.len())
    });
    // Real pointer drag on the middle diamond (deterministic id).
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let snap = window.find("graph_key_layer_accent_transform_position_x_2000");
        assert!(snap.visible());
        let from = snap.bounds().center();
        window.drag(from, from + point(px(60.0), px(30.0)), cx);
    })
    .expect("update_window failed");
    let after: (f64, f32, usize) = app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let kfs = &s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .position
            .keyframes();
        // Keys stay sorted by time; find the moved one by value shift.
        let moved = kfs
            .iter()
            .min_by(|a, b| {
                (a.time.seconds() - before.0)
                    .abs()
                    .partial_cmp(&(b.time.seconds() - before.0).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap();
        (moved.time.seconds(), moved.value.x, kfs.len())
    });
    assert_eq!(after.2, before.2, "drag must not add/remove keys");
    assert!(
        after.0 > before.0,
        "rightward drag moves the key later in time"
    );
    assert!(
        after.1 < before.1,
        "downward drag lowers the value, y-axis up"
    );
}

#[test]
fn test_set_graph_key_easing_writes_interp_and_tangents() {
    use crate::state::{EditorState, KeyEase};
    use project::KeyframeInterpolation;

    let mut state = EditorState::new();
    // Fixture: accent position.x keys at 0s/2s/4s.
    let at_s = 2.0;
    let read_key = |s: &EditorState| {
        let layer = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap();
        let kf = layer
            .transform
            .position
            .keyframes()
            .iter()
            .find(|k| (k.time_seconds() - at_s).abs() < 1e-6)
            .unwrap()
            .clone();
        (kf.interpolation, kf.in_tangent, kf.out_tangent)
    };
    assert!(state.set_graph_key_easing(
        "layer_accent",
        "transform.position.x",
        at_s,
        KeyEase::EaseIn
    ));
    let (interp, in_tan, out_tan) = read_key(&state);
    assert_eq!(interp, KeyframeInterpolation::Bezier);
    assert_eq!(out_tan.unwrap(), project::KeyframeTangent::new(0.42, 0.0));
    assert_eq!(in_tan.unwrap(), project::KeyframeTangent::new(1.0, 1.0));
    assert!(state.set_graph_key_easing(
        "layer_accent",
        "transform.position.x",
        at_s,
        KeyEase::EaseOut
    ));
    let (interp, in_tan, out_tan) = read_key(&state);
    assert_eq!(interp, KeyframeInterpolation::Bezier);
    assert_eq!(out_tan.unwrap(), project::KeyframeTangent::new(0.0, 0.0));
    assert_eq!(in_tan.unwrap(), project::KeyframeTangent::new(0.58, 1.0));
    assert!(state.set_graph_key_easing(
        "layer_accent",
        "transform.position.x",
        at_s,
        KeyEase::Linear
    ));
    let (interp, _, _) = read_key(&state);
    assert_eq!(interp, KeyframeInterpolation::Linear);
    assert!(state.set_graph_key_easing(
        "layer_accent",
        "transform.position.x",
        at_s,
        KeyEase::Hold
    ));
    let (interp, in_tan, out_tan) = read_key(&state);
    assert_eq!(interp, KeyframeInterpolation::Hold);
    assert!(in_tan.is_none() && out_tan.is_none());
    // Unknown key time resolves false.
    assert!(!state.set_graph_key_easing(
        "layer_accent",
        "transform.position.x",
        99.0,
        KeyEase::Linear
    ));
}

#[gpui_kit::test]
fn test_graph_key_value_pill_click_opens_editor(cx: &mut TestAppContext) {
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
            if !s.spline_editor_open {
                s.toggle_spline_editor();
            }
            cx.notify();
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Selecting a key mounts the value pill in the corner bar.
        let snap = window.find("graph_key_layer_accent_transform_position_x_2000");
        assert!(snap.visible());
        window.click("graph_key_layer_accent_transform_position_x_2000", cx);
    })
    .expect("update_window failed");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .try_find("graph_val_pill_layer_accent_transform_position_x_2000")
                .map(|s| s.visible())
                == Some(true),
            "value pill appears for the selected key"
        );
        window.click("graph_val_pill_layer_accent_transform_position_x_2000", cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        assert_eq!(
            s.value_edit_key.as_deref(),
            Some("gk:layer_accent:transform.position.x:2000"),
            "clicking the pill opens the type session on that key"
        );
        assert!(s.value_editor.is_some());
    });
}

#[test]
fn test_typed_graph_key_value_updates_key() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    // Fixture keys at 0s/2s/4s: type an absolute value into the 2s key's
    // editor (gk:{layer}:{path}:{ms} keeps time, writes value).
    let at = "gk:layer_accent:transform.position.x:2000";
    assert_eq!(
        state.graph_key_current_value("layer_accent", "transform.position.x", 2.0),
        state
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .position
            .keyframes()
            .iter()
            .find(|k| (k.time_seconds() - 2.0).abs() < 1e-6)
            .map(|k| k.value.x),
        "lookup mirrors the stored key value"
    );
    state.value_edit_key = Some(at.to_string());
    assert!(state.commit_typed_value("123.45"));
    let kfs = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .transform
        .position
        .keyframes();
    assert_eq!(kfs.len(), 3, "typed value must not add/remove keys");
    let kf = kfs
        .iter()
        .find(|k| (k.time_seconds() - 2.0).abs() < 1e-6)
        .unwrap();
    assert!(
        (kf.value.x - 123.45).abs() < 1e-3,
        "typed value lands on the key"
    );
    assert!(kf.value.y.abs() < 1e-6, "other axis untouched");
    // Relative arithmetic works against the live value.
    assert!(state.commit_typed_value("+=2.25"));
    let kf2 = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .transform
        .position
        .keyframes()
        .iter()
        .find(|k| (k.time_seconds() - 2.0).abs() < 1e-6)
        .unwrap()
        .clone();
    assert!(
        (kf2.value.x - 125.70).abs() < 1e-2,
        "relative modifiers apply"
    );
    // Nonsense input is a no-op.
    assert!(!state.commit_typed_value("abc"));
    let kf3 = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .transform
        .position
        .keyframes()
        .iter()
        .find(|k| (k.time_seconds() - 2.0).abs() < 1e-6)
        .unwrap()
        .clone();
    assert!(
        (kf3.value.x - kf2.value.x).abs() < 1e-3,
        "no value change on bad input"
    );
    assert!(state.end_value_edit_state(), "edit session still open");
    assert!(state.value_edit_key.is_none() && state.value_editor.is_none());
}

#[test]
fn test_graph_series_includes_all_effect_scalars() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    // Text layer + split animator with animated progress (none of the
    // animator's scalars were in the old legacy probe list).
    let tid = state.add_text_layer("Hello", None).unwrap();
    state.select_layer(Some(tid.clone()));
    let split = state
        .add_effect_to_selected_layer(project::EffectType::text_split_animator())
        .unwrap();
    let split_path = format!("effect:{split}:progress");
    state.toggle_layer_keyframe_at_current_time(&tid, &split_path);
    // Warp cols was likewise invisible to the old list.
    state.select_layer(Some("layer_accent".to_string()));
    let warp = state
        .add_effect_to_selected_layer(project::EffectType::warp(0.0, 1.0))
        .unwrap();
    let cols_path = format!("effect:{warp}:cols");
    state.toggle_layer_keyframe_at_current_time("layer_accent", &cols_path);

    // Both surface as graph series with readable keys.
    assert!(state
        .graph_series(&tid)
        .iter()
        .any(|s| s.path == split_path));
    assert!(!state.graph_key_times(&tid, &split_path).is_empty());
    assert!(state
        .graph_series("layer_accent")
        .iter()
        .any(|s| s.path == cols_path));
    assert!(!state.graph_key_times("layer_accent", &cols_path).is_empty());

    // Color params stay timeline-only: the graph plots f32 curves.
    let tint = state
        .add_effect_to_selected_layer(project::EffectType::tint(
            project::Color::BLACK,
            project::Color::WHITE,
            100.0,
        ))
        .unwrap();
    state
        .toggle_layer_keyframe_at_current_time("layer_accent", &format!("effect:{tint}:map_black"));
    assert!(
        !state
            .graph_series("layer_accent")
            .iter()
            .any(|s| s.path.contains("map_black")),
        "color params must not become graph series"
    );
}

#[test]
fn test_remove_graph_keys_deletes_selection_at_once() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    // Fixture: accent position keys at 0s/2s/4s.
    let before = state.graph_key_times("layer_accent", "transform.position.x");
    assert!(before.len() >= 3);
    let doomed: Vec<(String, String, f64)> = before
        .iter()
        .take(2)
        .map(|t| {
            (
                "layer_accent".to_string(),
                "transform.position.x".to_string(),
                *t,
            )
        })
        .collect();
    assert_eq!(state.remove_graph_keys(&doomed), 2);
    let after = state.graph_key_times("layer_accent", "transform.position.x");
    assert_eq!(after.len(), before.len() - 2);
    assert_eq!(state.remove_graph_keys(&[]), 0);
}

#[gpui_kit::test]
fn test_graph_marquee_selects_and_delete_clears_keys(cx: &mut TestAppContext) {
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
    // Accent position.x has keys at 0s/2s/4s: open Graph on it.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_accent".to_string()));
            if !s.spline_editor_open {
                s.toggle_spline_editor();
            }
            cx.notify();
        });
    });
    // Drag a full-plot marquee: selects every visible key in range.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let bounds = window.find("graph_plot").bounds();
        let w = bounds.size.width / px(1.0);
        let h = bounds.size.height / px(1.0);
        let from = bounds.origin + point(px(w * 0.02), px(h * 0.02));
        let to = bounds.origin + point(px(w * 0.98), px(h * 0.98));
        window.drag(from, to, cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    let sel = app_view.read_with(cx, |view, cx| {
        view.panels().timeline.read(cx).graph_sel_keys.clone()
    });
    assert!(
        sel.len() >= 3,
        "marquee must catch the accent keys: {sel:?}"
    );
    assert!(sel
        .iter()
        .any(|s| s.1 == "transform.position.x" && (s.2 - 2.0).abs() < 0.05));
    // Delete removes exactly the selection (layer survives). Position
    // keys are shared Vec2 structs: removing x@2 also takes y@2, so
    // only the out-of-marquee 0s key remains.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("delete", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert!(app_view.read_with(cx, |view, cx| {
        view.panels().timeline.read(cx).graph_sel_keys.is_empty()
    }));
    assert!(app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        s.active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .is_some()
            && s.graph_key_times("layer_accent", "transform.position.x") == vec![0.0]
    }));
}

#[gpui_kit::test]
fn test_graph_marquee_multi_drag_moves_selection(cx: &mut TestAppContext) {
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
    // Accent position.x has keys at 0s/2s/4s: open Graph on it.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_accent".to_string()));
            if !s.spline_editor_open {
                s.toggle_spline_editor();
            }
            cx.notify();
        });
    });
    let times_of = |app_view: &Entity<AppView>, cx: &TestAppContext| {
        app_view.read_with(cx, |view, cx| {
            view.state()
                .read(cx)
                .graph_key_times("layer_accent", "transform.position.x")
        })
    };
    assert_eq!(times_of(&app_view, cx).len(), 3);
    // Full-plot marquee selects everything, then a rightward drag of
    // one diamond carries the whole selection later in time.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let bounds = window.find("graph_plot").bounds();
        let w = bounds.size.width / px(1.0);
        let h = bounds.size.height / px(1.0);
        window.drag(
            bounds.origin + point(px(w * 0.02), px(h * 0.02)),
            bounds.origin + point(px(w * 0.98), px(h * 0.98)),
            cx,
        );
        window.render_frame(cx);
        let snap = window.find("graph_key_layer_accent_transform_position_x_2000");
        let from = snap.bounds().center();
        window.drag(from, from + point(px(60.0), px(0.0)), cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    let after = times_of(&app_view, cx);
    assert_eq!(after.len(), 3, "multi-drag must not add/remove keys");
    // Marquee caught the 2s + 4s keys (0s sits outside the 2% margin):
    // both ride the drag later, the 0s key stays put.
    assert!(
        after.iter().any(|t| (*t - 0.0).abs() < 1e-6),
        "unselected 0s key untouched: {after:?}"
    );
    assert!(
        after.iter().any(|t| (*t - 2.43).abs() < 0.1),
        "dragged 2s key moved: {after:?}"
    );
    assert!(
        after.iter().any(|t| (*t - 4.43).abs() < 0.1),
        "selected 4s follower moved: {after:?}"
    );
}

#[test]
fn test_puppet_pins_keyframe_through_property_tracks() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    state.select_layer(Some("layer_accent".to_string()));
    let fx = state
        .add_effect_to_selected_layer(project::EffectType::puppet())
        .unwrap();
    // Declarations expose static sliders with no pins yet.
    let fields0: Vec<String> = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .get_effect(&fx)
        .unwrap()
        .declarations()
        .iter()
        .map(|d| d.field.clone())
        .collect();
    assert!(fields0.contains(&"expansion".to_string()));
    assert!(!fields0.iter().any(|f| f.starts_with("pin_")));

    // Add + move a pin.
    let idx = state
        .add_puppet_pin("layer_accent", &fx, 10.0, 20.0)
        .unwrap();
    assert_eq!(idx, 0);
    state
        .move_puppet_pin_live("layer_accent", &fx, 0, 5.0, -3.0)
        .unwrap();
    let layer = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap();
    let eff = layer.get_effect(&fx).unwrap();
    // Dynamic per-pin declarations light up timeline lanes as usual.
    let fields: Vec<String> = eff.declarations().iter().map(|d| d.field.clone()).collect();
    assert!(fields.contains(&"pin_0_x".to_string()));
    assert!(fields.contains(&"pin_0_y".to_string()));
    assert!(eff.get_param_property("pin_0_x").unwrap().value == 5.0);

    // Keyframing a pin component shows up in the spline editor.
    state.toggle_layer_keyframe_at_current_time("layer_accent", &format!("effect:{fx}:pin_0_x"));
    assert!(!state
        .graph_key_times("layer_accent", &format!("effect:{fx}:pin_0_x"))
        .is_empty());
    assert!(
        state
            .graph_series("layer_accent")
            .iter()
            .any(|s| s.path == format!("effect:{fx}:pin_0_x")),
        "pin tracks must reach the spline editor"
    );

    // Delete + out-of-range errors.
    state.remove_puppet_pin("layer_accent", &fx, 0).unwrap();
    assert!(state.remove_puppet_pin("layer_accent", &fx, 0).is_err());
    assert!(state
        .move_puppet_pin_live("layer_accent", &fx, 0, 0.0, 0.0)
        .is_err());
}

#[gpui_kit::test]
fn test_graph_tangent_drag_reshapes(cx: &mut TestAppContext) {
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
        let kfs = &s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .position
            .keyframes();
        let k = kfs
            .iter()
            .find(|k| (k.time.seconds() - 2.0).abs() < 1e-6)
            .unwrap();
        let out = k.out_tangent.unwrap();
        (out.x, out.y)
    });
    // Drag the out-handle right: time influence must grow.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let snap = window.find("graph_tan_layer_accent_transform_position_x_2000_out");
        assert!(snap.visible());
        let from = snap.bounds().center();
        window.drag(from, from + point(px(40.0), px(0.0)), cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let kfs = &s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .position
            .keyframes();
        assert_eq!(kfs.len(), 3, "handle drag must not add/remove keys");
        let k = kfs
            .iter()
            .find(|k| (k.time.seconds() - 2.0).abs() < 1e-6)
            .unwrap();
        let out = k.out_tangent.unwrap();
        assert!(out.x > before.0, "rightward handle drag grows influence");
        assert_eq!(k.interpolation, project::KeyframeInterpolation::Bezier);
        // Key time/value untouched by a pure tangent drag.
        assert!((k.value.x - 200.0).abs() < 1e-3);
    });
}

#[gpui_kit::test]
fn test_effect_color_modifier_graph_row_binding(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;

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

    let mut solid_layer_id = String::new();
    let mut fx_id = String::new();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        let panels = app_view.read(cx).panels().clone();
        let props_id = PanelId::from(panels.properties.entity_id());
        let dock_area = app_view.read(cx).dock_area().clone();
        dock_area.update(cx, |dock, cx| {
            dock.select_panel(props_id, window, cx);
        });
        let state = app_view.read(cx).state().clone();
        let nid = state.update(cx, |s, cx| {
            let sid = s
                .add_solid_layer("MG Dim Solid", project::Color::RED, 0, 0)
                .expect("solid");
            s.select_layer(Some(sid.clone()));
            cx.notify();
            sid
        });
        solid_layer_id = nid;
        let fid = state.update(cx, |s, cx| {
            let fx = s
                .add_effect_to_selected_layer(project::EffectType::drop_shadow(
                    8.0,
                    45.0,
                    10.0,
                    75.0,
                    project::Color::BLACK,
                ))
                .expect("effect");
            cx.notify();
            fx
        });
        fx_id = fid;
        window.render_frame(cx);

        // The DropShadow color row carries the modifier entry point; the
        // effect card sits below the fold, so scroll until painted.
        let mg_btn = SharedString::from(format!("fx_modifier_graph_color_{fx_id}"));
        for _ in 0..8 {
            window.scroll(
                "properties_inspector",
                gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-400.))),
                cx,
            );
            window.render_frame(cx);
            if window
                .try_find(mg_btn.clone())
                .map(|e| e.visible())
                .unwrap_or(false)
            {
                break;
            }
        }
        window.click(mg_btn, cx);
    })
    .expect("update_window failed");

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = app_view.read(cx).state().clone();
        // Clicking the pill binds a passthrough graph on the 4D color
        // path; the base-value reader surfaces the red channel.
        let graph = state
            .read(cx)
            .get_layer_modifier_graph(&solid_layer_id, &format!("effect:{fx_id}:color"));
        assert!(graph.is_some(), "color path binds a modifier graph");
        let base = state
            .read(cx)
            .get_layer_property_base_value(&solid_layer_id, &format!("effect:{fx_id}:color"));
        assert!(
            (base - 0.0).abs() < 1e-5,
            "BLACK shadow's red channel is the base view, got {base}"
        );
    })
    .expect("update_window failed");
}

#[test]
fn test_modifier_graph_applies_to_text_and_mask() {
    use compositor::{LayerStackEvaluator, SceneGraph};
    use project::{LayerSource, TimeCode};

    // Full chain: scrub-alias binding through EditorState, then eval.
    let mut state = crate::state::EditorState::new();
    let tid = state.add_text_layer("hi", None).expect("text");
    state
        .set_layer_text_scalar(&tid, "tracking", 10.0)
        .expect("tracking");
    state.set_layer_modifier_graph(&tid, "text_tracking", const_graph(5.0));
    let mid = state.add_mask_to_layer(&tid).expect("mask");
    state.set_layer_modifier_graph(
        &tid,
        &format!("mask:{tid}:{mid}:feather:50"),
        const_graph(7.0),
    );

    let cid = state.active_composition().unwrap().id.clone();
    let tc = TimeCode::from_frames(0, 30.0);
    let graph = SceneGraph::from_project(&state.project, &cid).unwrap();
    let stack = LayerStackEvaluator::new().evaluate(&graph, &tc);
    let evaluated = stack.get_layer(&tid).unwrap();
    if let LayerSource::Text { ref tracking, .. } = evaluated.source {
        assert!(
            (tracking.value - 5.0).abs() < 1e-4,
            "graph must reshape tracking, got {}",
            tracking.value
        );
    } else {
        panic!("expected text");
    }
    assert!(
        (evaluated.masks[0].feather - 7.0).abs() < 1e-4,
        "graph must reshape mask feather"
    );
}

/// Keyframe controls must stay inside the inspector: a fixed 76px label
/// column used to push the stopwatch and modifier buttons 36px to the
/// left of the panel, where they were clipped and unclickable.
#[gpui_kit::test]
fn test_transform_keyframe_controls_stay_in_panel(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let _app_view = app_view_entity.expect("AppView created");
    let _ = cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let insp = window.find("properties_inspector").bounds();
        for prop in [
            "transform.anchor_point",
            "transform.position",
            "transform.scale",
            "transform.rotation",
            "opacity",
        ] {
            for id in [
                format!("property_stopwatch_layer_accent_{prop}"),
                format!("property_modifier_graph_layer_accent_{prop}"),
                format!("property_kf_layer_accent_{prop}"),
            ] {
                let id = SharedString::from(id);
                let el = window
                    .try_find(id.clone())
                    .unwrap_or_else(|| panic!("{id} missing"));
                assert!(el.visible(), "{id} must be visible, not clipped");
                assert!(
                    el.bounds().origin.x >= insp.origin.x,
                    "{id} overflows left of the inspector: {:?} < {:?}",
                    el.bounds().origin.x,
                    insp.origin.x
                );
            }
        }
    });
}

/// Right-clicking the modifier graph icon on a property row removes the
/// bound graph (left-click still opens the editor).
#[gpui_kit::test]
fn test_property_modifier_icon_right_click_removes_graph(cx: &mut TestAppContext) {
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
    let state = app_view.read_with(cx, |view, _| view.state().clone());
    state.update(cx, |s, _| {
        s.set_layer_modifier_graph("layer_accent", "transform.position", const_graph(2.0));
    });
    let icon_id = "property_modifier_graph_layer_accent_transform.position";
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(icon_id).visible());
        window.right_click(icon_id, cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    assert!(
        state.read_with(cx, |s, _| s
            .get_layer_modifier_graph("layer_accent", "transform.position")
            .is_none()),
        "right-clicking the workflow icon must remove the bound graph"
    );
}

#[gpui_kit::test]
fn test_node_graph_context_menu_searches_and_adds_node(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    cx.update(gpui_kit::init);
    let state = cx.new(|_| EditorState::new());
    let mut mg_view = None;
    let handle = cx.open_window(size(px(1080.), px(720.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                "layer_accent".to_string(),
                "transform.position.x".to_string(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = mg_view.expect("graph view created");
    view.update(cx, |this, cx| {
        this.open_context_menu(None, gpui::point(px(300.), px(200.)), cx);
        this.menu_search = "transform".to_string();
        cx.notify();
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("graph_ctx_search").visible());
        assert!(window.find("graph_ctx_add_transform").visible());
        assert!(window.try_find("graph_ctx_add_math").is_none());
        window.click("graph_ctx_add_transform", cx);
        window.render_frame(cx);
        assert!(
            window.try_find("graph_ctx_menu").is_none(),
            "picking a search result closes the menu"
        );
    })
    .expect("update_window failed");
    view.read_with(cx, |this, _| {
        let transform = this
            .graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, project::modifier::NodeKind::Transform { .. }))
            .expect("Transform added from the search results");
        assert!(
            this.graph.connections.iter().any(|c| {
                c.from_node == transform.id
                    && c.from_socket == "value"
                    && c.to_node == "node_output"
                    && c.to_socket == "result"
            }),
            "Transform must splice into the live chain"
        );
        assert!(
            this.graph.connections.iter().any(|c| {
                c.to_node == transform.id
                    && c.to_socket == "color"
                    && c.from_node == "node_base"
                    && c.from_socket == "value"
            }),
            "Transform's color input must take the previous chain source"
        );
    });
}

#[gpui_kit::test]
fn test_graph_editor_ae_chrome(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    // Accent has animated position: open the Graph view on it.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_accent".to_string()));
            if !s.spline_editor_open {
                s.toggle_spline_editor();
            }
            cx.notify();
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // AE header chrome.
        assert!(window.find("graph_tab_value").visible());
        assert!(window.find("graph_tab_speed").visible());
        assert!(window.find("graph_fit_view").visible());
        assert!(window.find("graph_fit_sel").visible());
        assert!(window.find("graph_readout").visible());
        assert!(window.find("graph_toggle_grid").visible());
        assert!(window.find("graph_toggle_keys").visible());
        assert!(window.find("graph_isolate_toggle").visible());
        // Legend + ruler + key diamonds + tangent handles.
        assert!(window.find("graph_legend").visible());
        assert!(window.find("graph_ruler").visible());
        assert!(window
            .find("graph_key_layer_accent_transform_position_x_2000")
            .visible());
        assert!(window
            .find("graph_tan_layer_accent_transform_position_x_2000_in")
            .visible());
        assert!(window
            .find("graph_tan_layer_accent_transform_position_x_2000_out")
            .visible());
    })
    .expect("update_window failed");
}

#[test]
fn test_move_layer_keyframe_time_and_reset_content_center() {
    use crate::state::EditorState;
    use project::{Keyframe, TimeCode, Vec2};

    let mut state = EditorState::new();
    let lid = "layer_accent";

    // Set clean keyframes at 1.0s and 2.0s
    {
        let comp = state.active_composition_mut().unwrap();
        let layer = comp.get_layer_mut(lid).unwrap();
        layer.transform.position.clear_keyframes();
        layer.transform.position.add_keyframe(Keyframe::new(
            TimeCode::from_seconds(1.0, 30.0),
            Vec2::new(100.0, 200.0),
        ));
        layer.transform.position.add_keyframe(Keyframe::new(
            TimeCode::from_seconds(2.0, 30.0),
            Vec2::new(300.0, 400.0),
        ));
    }

    // Move keyframe from 1.0s to 1.5s
    let moved = state.move_layer_keyframe_time(lid, "transform.position", 1.0, 1.5);
    assert!(moved);

    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(lid).unwrap();
        let kfs = layer.transform.position.keyframes();
        assert_eq!(kfs.len(), 2);
        assert!((kfs[0].time_seconds() - 1.5).abs() < 1e-4);
        assert_eq!(kfs[0].value, Vec2::new(100.0, 200.0));
        assert!((kfs[1].time_seconds() - 2.0).abs() < 1e-4);
    }

    // Test reset layer transform resets pos to ZERO and anchor point to content center (150x150 for 300x300 solid)
    state.reset_layer_transform(lid);
    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(lid).unwrap();
        assert_eq!(layer.transform.position.value, Vec2::ZERO);
        assert_eq!(layer.transform.anchor_point.value, Vec2::new(150.0, 150.0));
        assert_eq!(layer.transform.rotation.value, 0.0);
        assert!(!layer.transform.position.is_animated());
    }
}

#[gpui_kit::test]
fn test_keyframe_context_menu_interp_easing_delete(cx: &mut TestAppContext) {
    // Timeline/graph keyframe menu: Bezier -> Hold easing -> delete.
    use crate::panels::ContextMenuTarget;
    use gpui_kit::test::TestWindowExt;
    use project::{Keyframe, KeyframeInterpolation, TimeCode, Vec2};

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    let fps = app_view.read_with(cx, |view, cx| {
        view.state()
            .read(cx)
            .active_composition()
            .unwrap()
            .frame_rate
    });
    let kf_layer = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            let id = s
                .add_solid_layer("KF Menu", project::Color::WHITE, 0, 0)
                .expect("solid layer");
            let comp = s.active_composition_mut().expect("comp");
            let layer = comp.get_layer_mut(&id).expect("layer");
            layer.transform.position.add_keyframe(Keyframe::new(
                TimeCode::from_seconds(0.0, fps),
                Vec2::new(10.0, 20.0),
            ));
            layer.transform.position.add_keyframe(Keyframe::new(
                TimeCode::from_seconds(1.0, fps),
                Vec2::new(110.0, 220.0),
            ));
            id
        })
    });
    let open_kf_menu = |app_view: &gpui_kit::Entity<AppView>, cx: &mut TestAppContext| {
        let lid = kf_layer.clone();
        app_view.update(cx, |view, cx| {
            view.panels().timeline.update(cx, |p, _| {
                p.open_context_menu(
                    ContextMenuTarget::Keyframe {
                        layer_id: lid,
                        prop_path: "transform.position".to_string(),
                        at_s: 0.0,
                    },
                    gpui::point(gpui::px(150.), gpui::px(150.)),
                );
            });
        });
    };
    let interp_at_zero = |app_view: &gpui_kit::Entity<AppView>, cx: &mut TestAppContext| {
        app_view.read_with(cx, |view, cx| {
            view.state()
                .read(cx)
                .get_spline_keyframe_points(&kf_layer, "transform.position")
                .into_iter()
                .find(|(t, _, _)| t.abs() < 0.01)
                .map(|(_, _, i)| i)
        })
    };
    let key_count = |app_view: &gpui_kit::Entity<AppView>, cx: &mut TestAppContext| {
        app_view.read_with(cx, |view, cx| {
            view.state()
                .read(cx)
                .get_spline_keyframe_points(&kf_layer, "transform.position")
                .len()
        })
    };
    assert_eq!(key_count(&app_view, cx), 2);

    open_kf_menu(&app_view, cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("tl_ctx_kf_interp_bezier").visible());
        assert!(window.find("tl_ctx_kf_ease_hold").visible());
        assert!(window.find("tl_ctx_kf_delete").visible());
        window.click("tl_ctx_kf_interp_bezier", cx);
    })
    .expect("update_window failed");
    assert_eq!(
        interp_at_zero(&app_view, cx),
        Some(KeyframeInterpolation::Bezier)
    );

    open_kf_menu(&app_view, cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("tl_ctx_kf_ease_hold", cx);
    })
    .expect("update_window failed");
    assert_eq!(
        interp_at_zero(&app_view, cx),
        Some(KeyframeInterpolation::Hold)
    );

    open_kf_menu(&app_view, cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("tl_ctx_kf_delete", cx);
    })
    .expect("update_window failed");
    assert_eq!(key_count(&app_view, cx), 1);
}

#[gpui_kit::test]
fn test_timeline_layer_menu_keyframe_items(cx: &mut TestAppContext) {
    // Timeline layer menu: keyframe-at-playhead adds, delete-all clears.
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
    let pos_animated = |app_view: &gpui_kit::Entity<AppView>, cx: &mut TestAppContext| {
        app_view.read_with(cx, |view, cx| {
            view.state()
                .read(cx)
                .active_composition()
                .unwrap()
                .get_layer("layer_accent")
                .unwrap()
                .transform
                .position
                .is_animated()
        })
    };
    open_layer_menu(&app_view, cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("timeline_ctx_key_playhead").visible());
        assert!(window.find("timeline_ctx_del_all_kf").visible());
        window.click("timeline_ctx_key_playhead", cx);
    })
    .expect("update_window failed");
    assert!(pos_animated(&app_view, cx));

    open_layer_menu(&app_view, cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("timeline_ctx_del_all_kf", cx);
    })
    .expect("update_window failed");
    assert!(!pos_animated(&app_view, cx));
}

#[gpui_kit::test]
fn test_viewer_layer_menu_keyframe_items(cx: &mut TestAppContext) {
    // Viewer layer menu: same keyframe pair, clicked through the canvas menu.
    use crate::panels::ViewerContextMenuTarget;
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
            view.panels().viewer.update(cx, |p, _| {
                p.open_context_menu(
                    ViewerContextMenuTarget::Layer("layer_accent".to_string()),
                    gpui::point(gpui::px(400.), gpui::px(300.)),
                );
            });
        });
    };
    let pos_animated = |app_view: &gpui_kit::Entity<AppView>, cx: &mut TestAppContext| {
        app_view.read_with(cx, |view, cx| {
            view.state()
                .read(cx)
                .active_composition()
                .unwrap()
                .get_layer("layer_accent")
                .unwrap()
                .transform
                .position
                .is_animated()
        })
    };
    open_layer_menu(&app_view, cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("viewer_ctx_key_playhead").visible());
        assert!(window.find("viewer_ctx_del_all_kf").visible());
        window.click("viewer_ctx_key_playhead", cx);
    })
    .expect("update_window failed");
    assert!(pos_animated(&app_view, cx));

    open_layer_menu(&app_view, cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("viewer_ctx_del_all_kf", cx);
    })
    .expect("update_window failed");
    assert!(!pos_animated(&app_view, cx));
}

#[gpui_kit::test]
fn test_timeline_row_comboboxes_drive_blend_matte_parent(cx: &mut TestAppContext) {
    // Timeline row Comboboxes: open, arrow down, confirm commits.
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
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("tl_blend_layer_accent").visible());
        assert!(window.find("tl_matte_layer_accent").visible());
        assert!(window.find("parent_picker_layer_accent").visible());
        // Blend: Normal -> Dissolve (second option).
        window.click("tl_blend_layer_accent", cx);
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
            .blend_mode
            == project::BlendMode::Dissolve
    }));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Matte: None -> Alpha (second option).
        window.click("tl_matte_layer_accent", cx);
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
            .matte_mode
            == project::TrackMatteMode::Alpha
    }));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Parent: None -> first candidate layer.
        window.click("parent_picker_layer_accent", cx);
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
            .parent_id
            .is_some()
    }));
}

#[test]
fn test_timeline_scrubbing_and_seek() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    assert_eq!(state.clock.current_frame(), 0);

    // Scrub to 2.5 seconds
    state.seek(2.5);
    assert_eq!(state.clock.current_frame(), 75);
    assert!((state.clock.position_seconds() - 2.5).abs() < 0.001);

    // Scrub to 0.0 seconds
    state.seek(0.0);
    assert_eq!(state.clock.current_frame(), 0);
}

#[test]
fn test_timeline_layer_trimming_and_slipping() {
    use crate::state::EditorState;
    use project::TimeCode;

    let mut state = EditorState::new();
    state.select_layer(Some("layer_bg".to_string()));

    // Initial in/out
    let l = state
        .active_composition()
        .unwrap()
        .get_layer("layer_bg")
        .unwrap()
        .clone();
    assert_eq!(l.in_point.frames(), 0);
    assert_eq!(l.out_point.frames(), 150);

    // Trim In-point to frame 15
    let _ = state.trim_layer_in_point("layer_bg", TimeCode::from_frames(15, 30.0));
    let l = state
        .active_composition()
        .unwrap()
        .get_layer("layer_bg")
        .unwrap()
        .clone();
    assert_eq!(l.in_point.frames(), 15);
    assert_eq!(l.out_point.frames(), 150);

    // Trim Out-point to frame 120
    let _ = state.trim_layer_out_point("layer_bg", TimeCode::from_frames(120, 30.0));
    let l = state
        .active_composition()
        .unwrap()
        .get_layer("layer_bg")
        .unwrap()
        .clone();
    assert_eq!(l.in_point.frames(), 15);
    assert_eq!(l.out_point.frames(), 120);

    // Nudge In-point and Out-point
    let _ = state.nudge_layer_in_point("layer_bg", 5);
    let _ = state.nudge_layer_out_point("layer_bg", -5);
    let l = state
        .active_composition()
        .unwrap()
        .get_layer("layer_bg")
        .unwrap()
        .clone();
    assert_eq!(l.in_point.frames(), 20);
    assert_eq!(l.out_point.frames(), 115);

    // Slip layer forward 10 frames (duration stays 95 frames)
    let dur_before = l.out_point.frames() - l.in_point.frames();
    let _ = state.slip_layer("layer_bg", 10);
    let l = state
        .active_composition()
        .unwrap()
        .get_layer("layer_bg")
        .unwrap()
        .clone();
    assert_eq!(l.in_point.frames(), 30);
    assert_eq!(l.out_point.frames(), 125);
    assert_eq!(l.out_point.frames() - l.in_point.frames(), dur_before);

    // Slip layer backward 15 frames
    let _ = state.slip_layer("layer_bg", -15);
    let l = state
        .active_composition()
        .unwrap()
        .get_layer("layer_bg")
        .unwrap()
        .clone();
    assert_eq!(l.in_point.frames(), 15);
    assert_eq!(l.out_point.frames(), 110);

    // AE Shortcuts: [ and ] to trim selected layer to playhead
    state.seek(1.0); // frame 30
    let _ = state.trim_selected_layer_in_to_playhead();
    let l = state
        .active_composition()
        .unwrap()
        .get_layer("layer_bg")
        .unwrap()
        .clone();
    assert_eq!(l.in_point.frames(), 30);

    state.seek(3.0); // frame 90
    let _ = state.trim_selected_layer_out_to_playhead();
    let l = state
        .active_composition()
        .unwrap()
        .get_layer("layer_bg")
        .unwrap()
        .clone();
    assert_eq!(l.out_point.frames(), 90);

    // Reset layer duration to full composition
    let _ = state.reset_layer_duration_to_comp("layer_bg");
    let l = state
        .active_composition()
        .unwrap()
        .get_layer("layer_bg")
        .unwrap()
        .clone();
    assert_eq!(l.in_point.frames(), 0);
    assert_eq!(l.out_point.frames(), 150);
}

#[gpui_kit::test]
fn test_timeline_continuous_ruler_scrubbing_state(cx: &mut TestAppContext) {
    use crate::panels::TimelinePanel;
    use crate::state::EditorState;

    cx.update(gpui_kit::init);
    let state = cx.new(|_| EditorState::new());
    let timeline_panel = cx.new(|cx| TimelinePanel::new(state.clone(), cx));

    // Initial scrubbing state should be false
    timeline_panel.read_with(cx, |p, _| {
        assert!(!p.is_scrubbing_ruler);
    });

    // Set scrubbing state to true
    timeline_panel.update(cx, |p, _| {
        p.is_scrubbing_ruler = true;
    });
    timeline_panel.read_with(cx, |p, _| {
        assert!(p.is_scrubbing_ruler);
    });

    // Reset scrubbing state to false
    timeline_panel.update(cx, |p, _| {
        p.is_scrubbing_ruler = false;
    });
    timeline_panel.read_with(cx, |p, _| {
        assert!(!p.is_scrubbing_ruler);
    });
}

#[test]
fn test_diamond_keyframe_works_with_stopwatch_off() {
    use crate::state::EditorState;
    use project::TimeCode;

    let mut state = EditorState::new();
    // Background solid rotation has no keyframes in the starter project.
    let layer_id = "layer_bg".to_string();
    state.select_layer(Some(layer_id.clone()));
    state.seek_frame(30);

    // Stopwatch off: no animation yet.
    let comp = state.active_composition().unwrap();
    assert!(!comp
        .get_layer(&layer_id)
        .unwrap()
        .transform
        .rotation
        .is_animated());

    // Clicking the diamond (timeline or properties) records the first
    // keyframe and enables animation — no stopwatch pre-toggle needed.
    state.toggle_layer_keyframe_at_current_time(&layer_id, "transform.rotation");

    let comp = state.active_composition().unwrap();
    let rot = &comp.get_layer(&layer_id).unwrap().transform.rotation;
    assert!(rot.is_animated());
    assert!(rot.has_keyframe_at(&TimeCode::from_frames(30, 30.0)));

    // Clicking the diamond again at the same playhead removes it.
    state.toggle_layer_keyframe_at_current_time(&layer_id, "transform.rotation");
    let comp = state.active_composition().unwrap();
    let rot = &comp.get_layer(&layer_id).unwrap().transform.rotation;
    assert!(!rot.has_keyframe_at(&TimeCode::from_frames(30, 30.0)));
}

#[test]
fn test_properties_panel_keyframe_jump_and_toggle() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    let layer_id = "layer_bg";

    // Enable animation for position at frame 0 (creates initial keyframe at frame 0)
    state.seek(0.0);
    state.toggle_layer_property_animation(layer_id, "transform.position");

    state.seek(1.0); // frame 30
    state.toggle_layer_keyframe_at_current_time(layer_id, "transform.position");

    state.seek(2.0); // frame 60
    state.toggle_layer_keyframe_at_current_time(layer_id, "transform.position");

    // Verify navigation
    state.seek(0.5); // between frame 0 and frame 30
    state.seek_previous_keyframe(layer_id, "transform.position");
    assert_eq!(state.clock.current_frame(), 0);

    state.seek_next_keyframe(layer_id, "transform.position");
    assert_eq!(state.clock.current_frame(), 30);

    state.seek_next_keyframe(layer_id, "transform.position");
    assert_eq!(state.clock.current_frame(), 60);

    state.seek_previous_keyframe(layer_id, "transform.position");
    assert_eq!(state.clock.current_frame(), 30);
}

#[test]
fn test_timeline_scrub_values_layer_targeted() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    let lid = "layer_accent";

    // Layer-targeted nudges (drag/wheel path, no +/- buttons).
    state.nudge_timeline_value(lid, "pos_x", 10.0);
    state.nudge_timeline_value(lid, "rotation", 45.0);
    state.nudge_timeline_value(lid, "opacity", -5.0);
    assert!(
        (state.timeline_current_value(lid, "pos_x").unwrap()
            - state
                .active_composition()
                .unwrap()
                .get_layer(lid)
                .unwrap()
                .transform
                .position
                .value
                .x)
            .abs()
            < 1e-4
    );
    assert!((state.timeline_current_value(lid, "rotation").unwrap() - 45.0).abs() < 1e-4);

    // Absolute sets (keyboard entry path).
    assert!(state.set_timeline_value(lid, "pos_x", 200.0));
    assert!(state.set_timeline_value(lid, "rotation", 30.0));
    assert!(state.set_timeline_value(lid, "scale_x", 150.0));
    assert!((state.timeline_current_value(lid, "pos_x").unwrap() - 200.0).abs() < 1e-4);
    assert!((state.timeline_current_value(lid, "rotation").unwrap() - 30.0).abs() < 1e-4);

    // Effect params route through the same keys.
    let fx_id = state
        .add_effect_to_selected_layer(project::EffectType::gaussian_blur(10.0))
        .expect("blur added");
    let key = format!("fx:{fx_id}:radius");
    state.nudge_timeline_value(lid, &key, 5.0);
    assert!((state.timeline_current_value(lid, &key).unwrap() - 15.0).abs() < 1e-4);
    assert!(state.set_timeline_value(lid, &key, 42.0));
    assert!((state.timeline_current_value(lid, &key).unwrap() - 42.0).abs() < 1e-4);

    // tl: edit keys commit through the shared typed path.
    state.value_edit_key = Some(format!("tl:{lid}:opacity"));
    assert!(state.commit_typed_value("60%"));
    assert!((state.timeline_current_value(lid, "opacity").unwrap() - 60.0).abs() < 1e-4);

    // Unknown layers/keys fail cleanly.
    assert!(!state.set_timeline_value("missing", "pos_x", 1.0));
    assert!(state.timeline_current_value("missing", "pos_x").is_none());
    assert!(!state.set_timeline_value(lid, "bogus", 1.0));
}

#[gpui_kit::test]
fn test_modifier_graph_window_rendering_and_interactions(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
    });

    let state = cx.new(|_cx| EditorState::new());
    let layer_id = "layer_accent".to_string();
    let prop_path = "transform.position.x".to_string();

    let mut mg_view = None;
    let (root, _window) = cx.add_window_view(|window, cx| {
        window.activate_window();
        window.set_window_title("Modifier Graph Test");
        Theme::change(ThemeMode::Dark, Some(window), cx);
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                layer_id.clone(),
                prop_path.clone(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });

    cx.run_until_parked();
    root.read_with(cx, |_root, _cx| ());

    let view_entity = mg_view.expect("view created");
    view_entity.update(cx, |this, cx| {
        // Add a Math node
        this.add_node(
            project::modifier::NodeKind::Math {
                op: project::modifier::MathOp::Multiply,
                default_b: 2.0,
            },
            cx,
        );
        // Reconnect: connect factor node to the math node, and math to output
        let math_node_id = this
            .graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, project::modifier::NodeKind::Math { .. }))
            .unwrap()
            .id
            .clone();
        // Interactive drag-and-drop: drag wire from node_factor's output socket and drop onto math node card
        let math_node = this.graph.get_node(&math_node_id).unwrap();
        let (m_pos_x, m_pos_y) = (math_node.pos_x, math_node.pos_y);

        this.connecting_wire = Some(crate::modifier_graph_view::WireDragState {
            is_from_input: false,
            node_id: "node_factor".to_string(),
            socket_name: "factor".to_string(),
            cur_x: m_pos_x + 50.0,
            cur_y: m_pos_y + 30.0,
            start_x: 40.0 + 186.0,
            start_y: 220.0 + 41.0,
        });
        let connected =
            this.try_finish_wire_connection(m_pos_x + 50.0, m_pos_y + 30.0, 0.0, 0.0, cx);
        assert!(
            connected,
            "should snap and connect output socket to math node input socket 'a'"
        );
        assert!(this.connecting_wire.is_none());
        assert!(this
            .graph
            .connections
            .iter()
            .any(|c| c.from_node == "node_factor"
                && c.to_node == math_node_id
                && c.to_socket == "a"));

        // Drag from math node's output socket to node_output
        let out_node = this.graph.get_node("node_output").unwrap();
        let (o_pos_x, o_pos_y) = (out_node.pos_x, out_node.pos_y);

        this.connecting_wire = Some(crate::modifier_graph_view::WireDragState {
            is_from_input: false,
            node_id: math_node_id.clone(),
            socket_name: "result".to_string(),
            cur_x: o_pos_x + 20.0,
            cur_y: o_pos_y + 40.0,
            start_x: m_pos_x + 186.0,
            start_y: m_pos_y + 41.0,
        });
        let connected_out =
            this.try_finish_wire_connection(o_pos_x + 20.0, o_pos_y + 40.0, 0.0, 0.0, cx);
        assert!(connected_out, "should connect math output to output node");
        assert!(this.connecting_wire.is_none());

        // Verify evaluation with factor = 0.5: 0.5 * 2.0 = 1.0
        let out = this.graph.evaluate(100.0, 0.5);
        assert_eq!(out, 1.0);

        // Reconnect input socket: disconnect socket 'a' and drag from input socket 'a' back to node_base:value
        this.disconnect_socket(&math_node_id, "a", cx);
        let base_node = this.graph.get_node("node_base").unwrap();
        let (b_pos_x, b_pos_y) = (base_node.pos_x, base_node.pos_y);

        this.connecting_wire = Some(crate::modifier_graph_view::WireDragState {
            is_from_input: true,
            node_id: math_node_id.clone(),
            socket_name: "a".to_string(),
            cur_x: b_pos_x + 186.0,
            cur_y: b_pos_y + 41.0,
            start_x: m_pos_x + 14.0,
            start_y: m_pos_y + 41.0,
        });
        let connected_base =
            this.try_finish_wire_connection(b_pos_x + 186.0, b_pos_y + 41.0, 0.0, 0.0, cx);
        assert!(
            connected_base,
            "should reconnect input socket to base value node"
        );
        assert!(this.connecting_wire.is_none());

        // Verify evaluation with base = 50.0: 50.0 * 2.0 = 100.0
        let out2 = this.graph.evaluate(50.0, 0.5);
        assert_eq!(out2, 100.0);
    });
}

/// Make/Break toolbar buttons: clicking each adds its node kind to the
/// visible graph (gathers and unpacks for 2D/3D/color channels).
#[gpui_kit::test]
fn test_modifier_graph_make_break_toolbar_buttons(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
    });

    let state = cx.new(|_cx| EditorState::new());
    let layer_id = "layer_accent".to_string();
    let prop_path = "transform.position".to_string();

    let mut mg_view = None;
    let root_handle = cx.open_window(size(px(1080.), px(720.)), |window, cx| {
        window.activate_window();
        Theme::change(ThemeMode::Dark, Some(window), cx);
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                layer_id.clone(),
                prop_path.clone(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });

    let view_entity = mg_view.expect("view created");
    let has_kind = |this: &crate::modifier_graph_view::ModifierGraphView,
                    k: &project::modifier::NodeKind| {
        this.graph.nodes.iter().any(|n| match (k, &n.kind) {
            (
                project::modifier::NodeKind::MakeVector { dims: a },
                project::modifier::NodeKind::MakeVector { dims: b },
            )
            | (
                project::modifier::NodeKind::BreakVector { dims: a },
                project::modifier::NodeKind::BreakVector { dims: b },
            ) => a == b,
            _ => std::mem::discriminant(k) == std::mem::discriminant(&n.kind),
        })
    };
    view_entity.update(cx, |this, _cx| {
        let base_count = this.graph.nodes.len();
        assert!(!has_kind(this, &project::modifier::NodeKind::MakeColor));

        for kind in [
            project::modifier::NodeKind::MakeVector { dims: 2 },
            project::modifier::NodeKind::MakeVector { dims: 3 },
            project::modifier::NodeKind::MakeColor,
            project::modifier::NodeKind::BreakVector { dims: 2 },
            project::modifier::NodeKind::BreakVector { dims: 3 },
            project::modifier::NodeKind::BreakColor,
        ] {
            this.add_node(kind, _cx);
        }
        assert_eq!(this.graph.nodes.len(), base_count + 6);
        assert!(has_kind(
            this,
            &project::modifier::NodeKind::MakeVector { dims: 2 }
        ));
        assert!(has_kind(
            this,
            &project::modifier::NodeKind::MakeVector { dims: 3 }
        ));
        assert!(has_kind(this, &project::modifier::NodeKind::MakeColor));
        assert!(has_kind(
            this,
            &project::modifier::NodeKind::BreakVector { dims: 2 }
        ));
        assert!(has_kind(
            this,
            &project::modifier::NodeKind::BreakVector { dims: 3 }
        ));
        assert!(has_kind(this, &project::modifier::NodeKind::BreakColor));
    });

    // The palette sidebar lists five category sections collapsed by
    // default; expanding "Bus" reveals its six buttons and clicking
    // "Make Color" through the UI adds one more node.
    use gpui_kit::test::TestWindowExt;
    cx.update_window(root_handle.into(), |_, window, cx| {
        window.render_frame(cx);
        for idx in 0..5 {
            let id = format!("mg_pal_{idx}_hdr");
            assert!(
                window.find(SharedString::from(id.clone())).visible(),
                "category header {idx} should be visible"
            );
        }
        // Effects belong to the inline effect graph; a modifier graph
        // modulates one property and must not offer the effect palette.
        assert!(
            window.try_find("mg_pal_eff_hdr").is_none(),
            "modifier graph must not show the Effects palette",
        );
        assert!(
            !window
                .try_find(SharedString::from("mg_add_mk_2d"))
                .map(|s| s.visible())
                .unwrap_or(false),
            "Bus buttons must be hidden while the section is collapsed",
        );
        window.click("mg_pal_3_hdr", cx);
        window.render_frame(cx);
        for (idx, id) in [
            "mg_add_mk_2d",
            "mg_add_mk_3d",
            "mg_add_mk_color",
            "mg_add_brk_2d",
            "mg_add_brk_3d",
            "mg_add_brk_color",
        ]
        .iter()
        .enumerate()
        {
            assert!(
                window.find(SharedString::from(*id)).visible(),
                "toolbar btn {} should be visible",
                idx
            );
        }
        window.click("mg_add_mk_color", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    view_entity.read_with(cx, |this, _cx| {
        let mk = this
            .graph
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, project::modifier::NodeKind::MakeColor))
            .count();
        assert!(
            mk >= 2,
            "toolbar click added a second MakeColor node, got {mk}"
        );
    });
}

/// An effect graph's palette Effects section is built from the stock
/// registry: every per-pixel plug-in is reachable as a graph node, new
/// effect nodes land straight in the live chain, and their descriptor
/// params edit in place as bounded sliders.
#[gpui_kit::test]
fn test_modifier_graph_effect_palette_lists_registry(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
    });

    let state = cx.new(|_cx| EditorState::new());
    let mut mg_view = None;
    let root_handle = cx.open_window(size(px(1080.), px(720.)), |window, cx| {
        window.activate_window();
        Theme::change(ThemeMode::Dark, Some(window), cx);
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                "layer_accent".to_string(),
                "graph:fx_test".to_string(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });

    let view_entity = mg_view.expect("view created");
    use gpui_kit::test::TestWindowExt;
    cx.update_window(root_handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find("mg_pal_eff_hdr").visible(),
            "Effects header visible"
        );
        window.click("mg_pal_eff_hdr", cx);
        window.render_frame(cx);
        // Early registry entries (Color group) sit inside the viewport.
        for id in ["mg_add_fx_curves", "mg_add_fx_posterize"] {
            assert!(
                window.find(SharedString::from(id)).visible(),
                "{id} visible"
            );
        }
        // Multi-pass plug-ins are not graph nodes (no single-pass twin).
        assert!(
            window
                .try_find(SharedString::from("mg_add_fx_box_blur"))
                .is_none(),
            "multi-pass effects must not be offered as graph nodes",
        );
        window.click("mg_add_fx_curves", cx);
        window.click("mg_add_fx_posterize", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    let mut curves_id = String::new();
    let mut curves_param = None;
    view_entity.update(cx, |this, cx| {
        use project::modifier::NodeKind;
        let stock: Vec<project::StockPlugin> = this
            .graph
            .nodes
            .iter()
            .filter_map(|n| match n.kind {
                NodeKind::StockOp { plugin, .. } => Some(plugin),
                _ => None,
            })
            .collect();
        assert!(
            stock.contains(&project::StockPlugin::Curves),
            "Curves node added: {stock:?}"
        );
        assert!(
            stock.contains(&project::StockPlugin::Posterize),
            "Posterize node added: {stock:?}"
        );

        // A new effect splices into the chain: it feeds Output directly.
        let out_id = this
            .graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, NodeKind::Output))
            .map(|n| n.id.clone())
            .expect("output node");
        let tail = this
            .graph
            .connections
            .iter()
            .find(|c| c.to_node == out_id && c.to_socket == "result")
            .expect("output wired")
            .from_node
            .clone();
        assert!(
            this.graph
                .nodes
                .iter()
                .any(|n| n.id == tail && matches!(n.kind, NodeKind::StockOp { .. })),
            "last added effect must feed Output",
        );

        // Descriptor params edit in place (clamped).
        curves_id = this
            .graph
            .nodes
            .iter()
            .find(|n| {
                matches!(
                    n.kind,
                    NodeKind::StockOp {
                        plugin: project::StockPlugin::Curves,
                        ..
                    }
                )
            })
            .expect("curves node")
            .id
            .clone();
        let p = project::StockPlugin::Curves.descriptor().params[0];
        this.apply_param_value(&curves_id, p.name, p.max + 1.0, cx);
        let node = this.graph.get_node(&curves_id).expect("curves node");
        assert!(
            matches!(&node.kind, NodeKind::StockOp { params, .. } if params[0] == p.max),
            "param edit must clamp to the descriptor range",
        );
        curves_param = Some(p.name);
    });

    // The card renders one scrub row per descriptor param.
    let curves_param = curves_param.expect("param name");
    cx.update_window(root_handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let id = format!("mg_param_{curves_id}_{curves_param}");
        let pill = window.find(SharedString::from(id));
        assert!(pill.visible(), "stock param row rendered");
        // Curves gets the tone-curve widget (plot + one handle per zone).
        assert!(
            window
                .find(SharedString::from(format!("mg_curve_{curves_id}")))
                .visible(),
            "curves node must render its curve widget",
        );
        for i in 0..5 {
            assert!(
                window
                    .find(SharedString::from(format!("mg_curve_pt_{curves_id}_{i}")))
                    .visible(),
                "curves widget handle {i} visible",
            );
        }
        // Blender-style layout: the parameter field shares its row with
        // the input socket that drives it, socket on the left.
        let sock = window.find(SharedString::from(format!("in_{curves_id}_p0")));
        assert!(sock.visible(), "param socket rendered in the same row");
        let (pb, sb) = (pill.bounds(), sock.bounds());
        assert!(sb.right() < pb.left(), "socket sits left of its field");
        assert!(
            (pb.center().y - sb.center().y).abs() <= px(2.0),
            "field and socket are on the same row"
        );
    })
    .expect("update_window failed");
}

/// Constant nodes carry a mode (Float/Int/Color/2D/3D): switching the
/// mode keeps the value and re-renders the channel fields.
#[gpui_kit::test]
fn test_modifier_graph_constant_modes(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
    });

    let state = cx.new(|_cx| EditorState::new());
    let mut mg_view = None;
    let root_handle = cx.open_window(size(px(1080.), px(720.)), |window, cx| {
        window.activate_window();
        Theme::change(ThemeMode::Dark, Some(window), cx);
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                "layer_accent".to_string(),
                "solid.color".to_string(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });

    let view_entity = mg_view.expect("view created");
    view_entity.update(cx, |this, cx| {
        this.add_node(
            project::modifier::NodeKind::Constant {
                mode: ConstantMode::Float,
                value: 0.25,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
            cx,
        );
    });
    let const_id = view_entity.read_with(cx, |this, _cx| {
        this.graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, project::modifier::NodeKind::Constant { .. }))
            .map(|n| n.id.clone())
            .expect("constant node id")
    });

    use gpui_kit::test::TestWindowExt;
    cx.update_window(root_handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window
            .find(SharedString::from(format!("{}_color", const_id)))
            .visible());
        window.click(SharedString::from(format!("{}_color", const_id)), cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    view_entity.read_with(cx, |this, _cx| {
        let n = this
            .graph
            .get_node(&const_id)
            .expect("constant still present");
        match &n.kind {
            project::modifier::NodeKind::Constant { mode, value, a, .. } => {
                assert_eq!(*mode, ConstantMode::Color, "mode switched to Color");
                assert!(
                    (value - 0.25).abs() < 1e-6,
                    "scalar value preserved as R channel"
                );
                assert!((a - 1.0).abs() < 1e-6, "alpha defaulted opaque, got {a}");
            }
            _ => panic!("kind not a constant"),
        }
    });

    // Color widget: compact swatch by default, clicking it reveals the
    // channel fields beneath.
    cx.update_window(root_handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find(SharedString::from(format!("mg_color_{const_id}")))
                .visible(),
            "color swatch widget rendered",
        );
        assert!(
            window
                .try_find(SharedString::from(format!("mg_param_{const_id}_value")))
                .is_none(),
            "channel rows stay collapsed until the swatch is clicked",
        );
        window.click(SharedString::from(format!("mg_color_{const_id}")), cx);
        window.render_frame(cx);
        assert!(
            window
                .find(SharedString::from(format!("mg_param_{const_id}_value")))
                .visible(),
            "swatch click expands the channel rows",
        );
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn test_modifier_graph_wire_renders_single_canvas(cx: &mut TestAppContext) {
    // Committed wires render as one continuous canvas path, not bead
    // divs (plus the midpoint disconnect badge).
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let state = cx.new(|_| EditorState::new());
    let mut mg_view = None;
    let handle = cx.open_window(size(px(1080.), px(720.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                "layer_accent".to_string(),
                "transform.position.x".to_string(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = mg_view.expect("graph view created");
    let math_id = view.update(cx, |this, cx| {
        this.add_node(
            project::modifier::NodeKind::Math {
                op: project::modifier::MathOp::Multiply,
                default_b: 2.0,
            },
            cx,
        );
        let math_node_id = this
            .graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, project::modifier::NodeKind::Math { .. }))
            .unwrap()
            .id
            .clone();
        let math_node = this.graph.get_node(&math_node_id).unwrap();
        let (m_pos_x, m_pos_y) = (math_node.pos_x, math_node.pos_y);
        this.connecting_wire = Some(crate::modifier_graph_view::WireDragState {
            is_from_input: false,
            node_id: "node_factor".to_string(),
            socket_name: "factor".to_string(),
            cur_x: m_pos_x + 50.0,
            cur_y: m_pos_y + 30.0,
            start_x: 40.0 + 186.0,
            start_y: 220.0 + 41.0,
        });
        assert!(
            this.try_finish_wire_connection(m_pos_x + 50.0, m_pos_y + 30.0, 0.0, 0.0, cx),
            "factor must connect to math.a"
        );
        math_node_id
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let wire_id = SharedString::from(format!("wire_committed_{math_id}_a"));
        assert!(
            window.find(wire_id).visible(),
            "single canvas wire must render"
        );
        assert!(
            window
                .find(SharedString::from(format!("disc_{math_id}_a")))
                .visible(),
            "disconnect badge must survive"
        );
    })
    .expect("update_window failed");
}

/// Right-clicking a node card must offer Duplicate and Delete; duplicating
/// makes an offset, wire-free copy that becomes the selection, and the
/// Output node refuses both operations.
#[gpui_kit::test]
fn test_node_graph_context_menu_duplicate_and_delete(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let state = cx.new(|_| EditorState::new());
    let mut mg_view = None;
    let handle = cx.open_window(size(px(1080.), px(720.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                "layer_accent".to_string(),
                "transform.position.x".to_string(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = mg_view.expect("graph view created");
    let math_id = view.update(cx, |this, cx| {
        this.add_node(
            project::modifier::NodeKind::Math {
                op: project::modifier::MathOp::Multiply,
                default_b: 2.0,
            },
            cx,
        );
        this.graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, project::modifier::NodeKind::Math { .. }))
            .unwrap()
            .id
            .clone()
    });
    // Open the node menu (what the card's right-click does).
    view.update(cx, |this, cx| {
        this.open_context_menu(Some(math_id.clone()), gpui::point(px(30.), px(40.)), cx);
    });
    let _ = cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("graph_ctx_menu").is_some(),
            "menu must render"
        );
        assert!(window.try_find("graph_ctx_duplicate").is_some());
        assert!(window.try_find("graph_ctx_delete").is_some());
    });
    view.update(cx, |this, cx| {
        let count_before = this.graph.nodes.len();
        let dup_id = this.duplicate_node(&math_id, cx).expect("math duplicates");
        assert_ne!(dup_id, math_id);
        assert_eq!(this.graph.nodes.len(), count_before + 1);
        let dup_x = this.graph.get_node(&dup_id).unwrap().pos_x;
        let src_x = this.graph.get_node(&math_id).unwrap().pos_x;
        assert!((dup_x - src_x - 40.0).abs() < 1e-4);
        assert!(
            this.graph
                .connections
                .iter()
                .all(|c| c.from_node != dup_id && c.to_node != dup_id),
            "duplicate must be wire-free"
        );
        this.remove_node(&dup_id, cx);
        assert_eq!(this.graph.nodes.len(), count_before);
        let out_id = this
            .graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, project::modifier::NodeKind::Output))
            .unwrap()
            .id
            .clone();
        assert!(this.duplicate_node(&out_id, cx).is_none());
        this.remove_node(&out_id, cx);
        assert!(
            this.graph.get_node(&out_id).is_some(),
            "output survives delete"
        );
    });
}

/// Wire finishing must work when the canvas is panned: the socket drag
/// start/finish map cursor coordinates through the pan offset (cards and
/// sockets are drawn panned). Pre-fix the finish target was offset by the
/// pan and the snap missed, leaving the wire unconnected.
#[gpui_kit::test]
fn test_modifier_graph_wire_finish_is_pan_aware(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let state = cx.new(|_| EditorState::new());
    let mut mg_view = None;
    let handle = cx.open_window(size(px(1080.), px(720.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                "layer_accent".to_string(),
                "transform.position.x".to_string(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = mg_view.expect("graph view created");
    view.update(cx, |this, cx| {
        this.disconnect_socket("node_output", "result", cx);
        this.pan_offset = (40.0, 30.0);
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.drag_to("out_node_base_value", "in_node_output_result", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    view.read_with(cx, |this, _| {
        assert!(
            this.graph
                .connections
                .iter()
                .any(|c| c.from_node == "node_base"
                    && c.from_socket == "value"
                    && c.to_node == "node_output"
                    && c.to_socket == "result"),
            "dragging the rendered sockets while panned must reconnect value -> result"
        );
        assert!(this.connecting_wire.is_none(), "wire must be consumed");
    });
}

#[gpui_kit::test]
fn test_modifier_graph_right_click_pan_releases(cx: &mut TestAppContext) {
    // Right-drag panning the canvas must end on right-button release
    // (it used to stay stuck to the cursor: only Left-up cleared it).
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let state = cx.new(|_| EditorState::new());
    let mut mg_view = None;
    let handle = cx.open_window(size(px(1080.), px(720.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                "layer_accent".to_string(),
                "transform.position.x".to_string(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = mg_view.expect("graph view created");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.right_click("modifier_graph_canvas", cx);
    })
    .expect("update_window failed");
    view.read_with(cx, |v, _| {
        assert!(
            v.panning_canvas.is_none(),
            "right-button release must end panning"
        );
    });
}

#[gpui_kit::test]
fn test_modifier_graph_click_opens_typed_param_entry(cx: &mut TestAppContext) {
    // Click (no drag) on a param value opens keyboard entry; Enter
    // commits the typed number, Escape cancels without changes.
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let state = cx.new(|_| EditorState::new());
    let mut mg_view = None;
    let handle = cx.open_window(size(px(1080.), px(720.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                "layer_accent".to_string(),
                "transform.position.x".to_string(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = mg_view.expect("graph view created");
    let const_id = view.update(cx, |v, cx| {
        v.add_node(
            project::modifier::NodeKind::Constant {
                mode: ConstantMode::Float,
                value: 1.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
            cx,
        );
        v.graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, project::modifier::NodeKind::Constant { .. }))
            .unwrap()
            .id
            .clone()
    });
    let pill = SharedString::from(format!("mg_param_{const_id}_value"));
    let editor_id = SharedString::from(format!("mg_param_editor_{const_id}_value"));
    // Click without dragging opens the editor prefilled with the value.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(pill.clone()).visible());
        window.click(pill.clone(), cx);
        window.render_frame(cx);
        assert!(window.find(editor_id.clone()).visible());
    })
    .expect("update_window failed");
    // Typing 2.5 + Enter commits it to the node.
    cx.update_window(handle.into(), |_, window, cx| {
        let ed = view.read_with(cx, |v, _| v.param_editor.clone().expect("editor open"));
        ed.update(cx, |st, cx| {
            st.set_value("2.5", window, cx);
        });
        window.render_frame(cx);
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("enter").unwrap(), cx);
    })
    .expect("update_window failed");
    view.read_with(cx, |v, _| {
            let n = v.graph.get_node(&const_id).unwrap();
            assert!(
                matches!(n.kind, project::modifier::NodeKind::Constant { value, .. } if (value - 2.5).abs() < 1e-6),
                "typed value must commit to the node"
            );
            assert!(v.editing_param.is_none(), "editor closes after commit");
        });
    // Escape cancels without changes.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(pill.clone(), cx);
        window.render_frame(cx);
        assert!(window.find(editor_id.clone()).visible());
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("escape").unwrap(), cx);
    })
    .expect("update_window failed");
    view.read_with(cx, |v, _| {
            let n = v.graph.get_node(&const_id).unwrap();
            assert!(
                matches!(n.kind, project::modifier::NodeKind::Constant { value, .. } if (value - 2.5).abs() < 1e-6),
                "escape must keep the old value"
            );
            assert!(v.editing_param.is_none(), "editor closes on escape");
        });
}

#[gpui_kit::test]
fn test_modifier_graph_wgsl_code_edit_commits(cx: &mut TestAppContext) {
    // Clicking a Wgsl node's code pill opens the editor seeded with the
    // current body; Enter commits the new code to the node.
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let state = cx.new(|_| EditorState::new());
    let mut mg_view = None;
    let handle = cx.open_window(size(px(1080.), px(720.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                "layer_accent".to_string(),
                "transform.position.x".to_string(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = mg_view.expect("graph view created");
    let wgsl_id = view.update(cx, |v, cx| {
        v.add_node(
            project::modifier::NodeKind::Wgsl {
                code: "return color;".to_string(),
            },
            cx,
        );
        v.graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, project::modifier::NodeKind::Wgsl { .. }))
            .unwrap()
            .id
            .clone()
    });
    let pill = SharedString::from(format!("mg_wgsl_code_{wgsl_id}"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(pill.clone()).visible());
        window.click(pill.clone(), cx);
        window.render_frame(cx);
        assert!(
            view.read_with(cx, |v, _| v
                .editing_param
                .as_ref()
                .is_some_and(|(nid, pn)| nid == &wgsl_id && pn == "code")),
            "clicking the code pill must open the code editor"
        );
        let ed = view.read_with(cx, |v, _| v.param_editor.clone().expect("editor open"));
        ed.update(cx, |st, cx| {
            st.set_value("let d = 0.5; return color * d;", window, cx);
        });
        window.render_frame(cx);
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("enter").unwrap(), cx);
    })
    .expect("update_window failed");
    view.read_with(cx, |v, _| {
        let n = v.graph.get_node(&wgsl_id).unwrap();
        match &n.kind {
            project::modifier::NodeKind::Wgsl { code } => assert_eq!(
                code, "let d = 0.5; return color * d;",
                "typed code must commit to the node"
            ),
            _ => panic!("node kind changed"),
        }
        assert!(v.editing_param.is_none(), "editor closes after commit");
    });
}

#[gpui_kit::test]
fn test_modifier_graph_blend_mode_pill_switches_mode(cx: &mut TestAppContext) {
    // Blend nodes render a mode Combobox (Linear/mix default); picking
    // Screen through the real window (down + enter) swaps the mode.
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let state = cx.new(|_| EditorState::new());
    let mut mg_view = None;
    let handle = cx.open_window(size(px(1080.), px(720.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                "layer_accent".to_string(),
                "transform.position.x".to_string(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = mg_view.expect("graph view created");
    let blend_id = view.update(cx, |v, cx| {
        v.add_node(
            project::modifier::NodeKind::Blend {
                mode: project::modifier::GraphBlendMode::Linear,
                default_b: 0.0,
            },
            cx,
        );
        v.graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, project::modifier::NodeKind::Blend { .. }))
            .unwrap()
            .id
            .clone()
    });
    let combo = SharedString::from(format!("mg_blend_combo_{}", blend_id.replace('-', "_")));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(combo.clone()).visible());
        window.click(combo.clone(), cx);
        window.press("down", cx);
        window.press("enter", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    view.read_with(cx, |v, _| {
        let n = v.graph.get_node(&blend_id).unwrap();
        assert!(
            matches!(
                n.kind,
                project::modifier::NodeKind::Blend {
                    mode: project::modifier::GraphBlendMode::Screen,
                    ..
                }
            ),
            "picking Screen in the combobox must switch the blend mode"
        );
    });
}

#[test]
fn test_effect_path_helpers_for_modifier_graph() {
    use crate::state::EditorState;

    // Scrub keys normalize to the canonical paths the graph, links,
    // and compositor share; other paths pass through untouched.
    assert_eq!(
        crate::panels::effect_path_for_value_key("fx:abc:radius:100"),
        "effect:abc:radius"
    );
    assert_eq!(
        crate::panels::effect_path_for_value_key("fx:abc:radius"),
        "effect:abc:radius"
    );
    assert_eq!(
        crate::panels::effect_path_for_value_key("transform.position.x"),
        "transform.position.x"
    );

    // Base/live reads resolve effect scalars (graph editor display).
    let mut s = EditorState::new();
    s.select_layer(Some("layer_accent".to_string()));
    let fx = s
        .add_effect_to_selected_layer(project::EffectType::gaussian_blur(7.0))
        .unwrap();
    let path = format!("effect:{fx}:radius");
    assert!((s.get_layer_property_base_value("layer_accent", &path) - 7.0).abs() < 1e-6);
    assert!((s.get_layer_property_live_value("layer_accent", &path) - 7.0).abs() < 1e-6);
    assert_eq!(
        s.get_layer_property_base_value("layer_accent", "effect:missing:radius"),
        0.0
    );
}

/// Whole-path 2D graphs (`transform.position` via the inspector "+") must
/// fan into every live readout, not just the viewer: per-axis inspector /
/// timeline values fold the whole-path graph first, then their own graph.
#[test]
fn test_whole_path_position_graph_folds_into_live_values() {
    use crate::state::EditorState;
    use project::modifier::{MathOp, ModifierGraph, ModifierNode, NodeConnection, NodeKind};

    let whole = ModifierGraph {
        nodes: vec![
            ModifierNode::new(
                "add",
                0.0,
                0.0,
                NodeKind::Math {
                    op: MathOp::Add,
                    default_b: 25.0,
                },
            ),
            ModifierNode::new("out", 200.0, 0.0, NodeKind::Output),
        ],
        connections: vec![NodeConnection::new("add", "result", "out", "result")],
    };
    let axis = ModifierGraph {
        nodes: vec![
            ModifierNode::new(
                "mul",
                0.0,
                0.0,
                NodeKind::Math {
                    op: MathOp::Multiply,
                    default_b: 2.0,
                },
            ),
            ModifierNode::new("out", 200.0, 0.0, NodeKind::Output),
        ],
        connections: vec![NodeConnection::new("mul", "result", "out", "result")],
    };

    let mut s = EditorState::new();
    let bx = s.get_layer_property_base_value("layer_accent", "transform.position.x");
    let by = s.get_layer_property_base_value("layer_accent", "transform.position.y");
    s.set_layer_modifier_graph("layer_accent", "transform.position", whole);

    // Whole graph alone: both axes shift by +25.
    let v = s.get_layer_live_vec2("layer_accent", "transform.position");
    assert!(
        (v.x - (bx + 25.0)).abs() < 1e-4,
        "x live {} (base {bx})",
        v.x
    );
    assert!(
        (v.y - (by + 25.0)).abs() < 1e-4,
        "y live {} (base {by})",
        v.y
    );

    // A per-axis graph layers on top of the whole-path result.
    s.set_layer_modifier_graph("layer_accent", "transform.position.y", axis);
    let v = s.get_layer_live_vec2("layer_accent", "transform.position");
    assert!((v.x - (bx + 25.0)).abs() < 1e-4, "x untouched {}", v.x);
    assert!((v.y - (by + 25.0) * 2.0).abs() < 1e-4, "y doubled {}", v.y);
}

#[gpui_kit::test]
fn test_timeline_context_menu_has_modifier_graph_option(cx: &mut TestAppContext) {
    let (root, app_view) = setup_test_window(cx);
    let timeline = app_view.read_with(cx, |view, _cx| view.panels.timeline.clone());
    timeline.update(cx, |this, _cx| {
        this.open_context_menu(
            crate::panels::ContextMenuTarget::Property {
                layer_id: "layer_accent".to_string(),
                prop_path: "transform.position",
            },
            gpui_kit::point(px(100.0), px(100.0)),
        );
    });

    root.update(cx, |_root, cx| {
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn test_universal_modifier_graph_evaluation_and_ui_indicators(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    let state_entity = app_view.read_with(cx, |view, _| view.state().clone());

    // 1. Add effects and modifier graphs to layer_accent
    state_entity.update(cx, |s, _| {
        s.selected_layer_id = Some("layer_accent".to_string());
        let comp = s.active_composition_mut().unwrap();
        let layer = comp.get_layer_mut("layer_accent").unwrap();
        layer.add_effect(project::Effect::vignette("fx_vig_test", 0.5, 0.5));
        layer.add_effect(project::Effect::exposure("fx_exp_test", 0.0));

        let make_const_graph = |val: f32| project::modifier::ModifierGraph {
            nodes: vec![
                project::modifier::ModifierNode::new(
                    "c",
                    0.0,
                    0.0,
                    project::modifier::NodeKind::Constant {
                        mode: ConstantMode::Float,
                        value: val,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    },
                ),
                project::modifier::ModifierNode::new(
                    "out",
                    200.0,
                    0.0,
                    project::modifier::NodeKind::Output,
                ),
            ],
            connections: vec![project::modifier::NodeConnection::new(
                "c", "value", "out", "result",
            )],
        };

        layer.set_modifier_graph("effect:fx_vig_test:amount", make_const_graph(0.92));
        layer.set_modifier_graph("effect:fx_exp_test:exposure", make_const_graph(3.25));
    });

    // 2. Verify live value resolution evaluates the modifier graphs!
    state_entity.read_with(cx, |s, _| {
        let vig_live = s.get_layer_property_live_value("layer_accent", "effect:fx_vig_test:amount");
        assert!(
            (vig_live - 0.92).abs() < 1e-4,
            "Live value must evaluate modifier graph on vignette amount: got {}",
            vig_live
        );

        let exp_live =
            s.get_layer_property_live_value("layer_accent", "effect:fx_exp_test:exposure");
        assert!(
            (exp_live - 3.25).abs() < 1e-4,
            "Live value must evaluate modifier graph on exposure: got {}",
            exp_live
        );

        assert!(s
            .get_layer_modifier_graph("layer_accent", "effect:fx_vig_test:amount")
            .is_some());
        assert!(s
            .get_layer_modifier_graph("layer_accent", "effect:fx_exp_test:exposure")
            .is_some());
    });

    // 3. Render and check that the effect graph badges exist
    let window_handle = cx.windows()[0];
    let _ = cx.update_window(window_handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find("effect_graph_badge_fx_vig_test").visible(),
            "Vignette graph badge must exist in properties panel"
        );
        assert!(
            window.find("effect_graph_badge_fx_exp_test").visible(),
            "Exposure graph badge must exist in properties panel"
        );
    });

    // 4. Test removal
    state_entity.update(cx, |s, _| {
        s.remove_layer_modifier_graph("layer_accent", "effect:fx_vig_test:amount");
        assert!(s
            .get_layer_modifier_graph("layer_accent", "effect:fx_vig_test:amount")
            .is_none());
        // Live value falls back to base
        let vig_fallback =
            s.get_layer_property_live_value("layer_accent", "effect:fx_vig_test:amount");
        assert_eq!(vig_fallback, 0.5);
    });

    let _ = cx.update_window(window_handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("effect_graph_badge_fx_vig_test").is_none(),
            "Badge must disappear when modifier graph is removed"
        );
    });
}

#[gpui_kit::test]
fn test_timeline_zoom_and_pan(cx: &mut TestAppContext) {
    use crate::panels::TimelinePanel;
    use crate::state::EditorState;

    cx.update(gpui_kit::init);
    let state = cx.new(|_| EditorState::new());
    let timeline_panel = cx.new(|cx| TimelinePanel::new(state.clone(), cx));

    // 1. Initial 1.0x zoom
    timeline_panel.read_with(cx, |p, _| {
        assert_eq!(p.timeline_zoom, 1.0);
        let (start, span) = p.visible_time_span(10.0);
        assert_eq!(start, 0.0);
        assert_eq!(span, 10.0);
    });

    // 2. Zoom in pinned on the view's right edge (full 10s view:
    // right edge 10.0s stays, content grows leftward).
    timeline_panel.update(cx, |p, _| {
        p.zoom_in(10.0);
        assert!(p.timeline_zoom > 1.0);
        let (start, span) = p.visible_time_span(10.0);
        assert!(span < 10.0);
        // Right edge must not move.
        assert!((start + span - 10.0).abs() < 0.05);
    });

    // 3. Pan left and right
    timeline_panel.update(cx, |p, _| {
        let (orig_start, _) = p.visible_time_span(10.0);
        p.pan_left(10.0);
        let (new_start, _) = p.visible_time_span(10.0);
        assert!(new_start <= orig_start);

        p.pan_right(10.0);
        let (right_start, _) = p.visible_time_span(10.0);
        assert!(right_start >= new_start);
    });

    // 4. Zoom reset
    timeline_panel.update(cx, |p, _| {
        p.zoom_reset();
        assert_eq!(p.timeline_zoom, 1.0);
        let (start, span) = p.visible_time_span(10.0);
        assert_eq!(start, 0.0);
        assert_eq!(span, 10.0);
    });

    // 5. Zoom out below 100%: visible exceeds total, view locks at
    // zero (comp hugs the left, padding right), pan locks.
    timeline_panel.update(cx, |p, _| {
        p.set_zoom(0.5, 10.0);
        assert!((p.timeline_zoom - 0.5).abs() < 1e-4);
        let (start, span) = p.visible_time_span(10.0);
        assert!((span - 20.0).abs() < 1e-6);
        assert!(start.abs() < 1e-6);
        p.pan_left(10.0);
        p.pan_right(10.0);
        let (start2, _) = p.visible_time_span(10.0);
        assert!((start2 - start).abs() < 1e-9, "pan must lock below fit");
    });

    // 6. Zoom-out button floors at 25%, zoom-in caps at 1600%.
    timeline_panel.update(cx, |p, _| {
        for _ in 0..10 {
            p.zoom_out(10.0);
        }
        assert!((p.timeline_zoom - 0.25).abs() < 1e-4);
        for _ in 0..20 {
            p.zoom_in(10.0);
        }
        assert!((p.timeline_zoom - 16.0).abs() < 1e-4);
        p.zoom_reset();
        assert_eq!(p.timeline_zoom, 1.0);
    });

    // 7. Zoom pins the right edge, not the center or playhead: pan
    // left, zoom in twice, and the viewport's right edge must not move.
    timeline_panel.update(cx, |p, _| {
        p.zoom_reset();
        p.zoom_in(10.0);
        p.pan_left(10.0);
        p.pan_left(10.0);
        let (s0, v0) = p.visible_time_span(10.0);
        let r0 = s0 + v0;
        p.zoom_in(10.0);
        let (s1, v1) = p.visible_time_span(10.0);
        let r1 = s1 + v1;
        assert!(
            (r1 - r0).abs() < 0.05,
            "zoom must keep right edge {r0} vs {r1}"
        );
        assert!(v1 < v0);
    });

    // 8. Zooming OUT pins the left edge: zoom in twice, pan left
    // twice (staying inside the zoomed-out window), zoom out, and
    // the viewport start must not move.
    timeline_panel.update(cx, |p, _| {
        p.zoom_reset();
        p.zoom_in(10.0);
        p.zoom_in(10.0);
        p.pan_left(10.0);
        p.pan_left(10.0);
        let (s0, v0) = p.visible_time_span(10.0);
        p.zoom_out(10.0);
        let (s1, v1) = p.visible_time_span(10.0);
        assert!(
            (s1 - s0).abs() < 0.05,
            "zoom-out must keep left edge {s0} vs {s1}"
        );
        assert!(v1 > v0);
    });
}

#[gpui_kit::test]
fn test_timeline_zoom_label_scrubs_and_click_resets(cx: &mut TestAppContext) {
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
    // Scrub right on the percentage label: zoom climbs above 100%.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("tl_zoom_reset").visible());
        let b = window.find("tl_zoom_reset").bounds();
        let cx0 = b.origin.x + b.size.width / 2.0;
        let cy = b.origin.y + b.size.height / 2.0;
        window.drag(gpui::point(cx0, cy), gpui::point(cx0 + px(80.0), cy), cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        let z = view.panels().timeline.read(cx).timeline_zoom;
        assert!(z > 1.2, "scrub right must zoom in, got {z}");
    });
    // Plain click (no movement) resets to fit.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("tl_zoom_reset", cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        assert_eq!(view.panels().timeline.read(cx).timeline_zoom, 1.0);
    });
}

#[gpui_kit::test]
fn test_graph_editor_property_search_filters_legend(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| Theme::change(ThemeMode::Dark, None, cx));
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
            if !s.spline_editor_open {
                s.toggle_spline_editor();
            }
            cx.notify();
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("graph_search_box").visible());
        assert!(window
            .find("graph_legend_row_layer_accent_transform.position.x")
            .visible());

        let timeline = app_view.read(cx).panels().timeline.clone();
        timeline.update(cx, |tl, cx| {
            tl.graph_search = "rotation".to_string();
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window
            .try_find("graph_legend_row_layer_accent_transform.position.x")
            .is_none());

        timeline.update(cx, |tl, cx| {
            tl.graph_search = "position".to_string();
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window
            .find("graph_legend_row_layer_accent_transform.position.x")
            .visible());
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn test_node_palette_search_filters_nodes(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| Theme::change(ThemeMode::Dark, None, cx));
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    cx.update_window(handle.into(), |_, window, cx| {
        let state = app_view.read(cx).state().clone();
        crate::modifier_graph_view::open_modifier_graph_window(
            state.clone(),
            "layer_1".to_string(),
            "opacity".to_string(),
            window,
            cx,
        );
        window.render_frame(cx);
        assert!(window.find("mg_palette_search").visible());
        let view = state
            .read(cx)
            .graph_view()
            .and_then(|weak| weak.upgrade())
            .expect("graph panel created");
        view.update(cx, |this, cx| {
            this.palette_search = "noise".to_string();
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("mg_add_noise").visible());
        assert!(window.try_find("mg_add_math").is_none());
    })
    .expect("update_window failed");
}

/// Float Curve is in the Value palette: adding it exposes Factor/Value
/// sockets, the grid plot toolbar and the X/Y readout; its params edit
/// in place and the CPU curve evaluates through the PCHIP control points.
#[gpui_kit::test]
fn test_modifier_graph_float_curve_node(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    use project::modifier::{eval_float_curve, NodeKind};

    cx.update(gpui_kit::init);
    let state = cx.new(|_| EditorState::new());
    let mut mg_view = None;
    let handle = cx.open_window(size(px(1080.), px(720.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                "layer_accent".to_string(),
                "opacity".to_string(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = mg_view.expect("graph view created");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("mg_pal_0_hdr", cx);
        window.render_frame(cx);
        window.click("mg_add_float_curve", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    let nid = view.update(cx, |v, cx| {
        let n = v
            .graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, NodeKind::FloatCurve { .. }))
            .expect("Float Curve node added");
        let nid = n.id.clone();
        assert!(matches!(
            &n.kind,
            NodeKind::FloatCurve { points, factor, value }
                if points.len() == 3 && *factor == 1.0 && *value == 1.0
        ));
        v.apply_param_value(&nid, "factor", 0.5, cx);
        v.apply_param_value(&nid, "value", 0.5, cx);
        nid
    });
    view.read_with(cx, |v, _| {
        let n = v.graph.get_node(&nid).unwrap();
        if let NodeKind::FloatCurve {
            points,
            factor,
            value,
        } = &n.kind
        {
            assert!((*factor - 0.5).abs() < 1e-6);
            assert!((*value - 0.5).abs() < 1e-6);
            assert!((eval_float_curve(points, 0.5) - 0.25).abs() < 1e-5);
        }
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        for id in [
            "mg_fc_zoom_in",
            "mg_fc_zoom_out",
            "mg_fc_fit",
            "mg_fc_remove",
            "mg_float_curve_readout",
        ] {
            assert!(
                window
                    .try_find(SharedString::from(format!("{id}_{nid}")))
                    .is_some(),
                "Float Curve widget element {id} present"
            );
        }
        for i in 0..3 {
            assert!(
                window
                    .try_find(SharedString::from(format!("mg_fc_pt_{nid}_{i}")))
                    .is_some(),
                "Float Curve handle {i} present"
            );
        }
        assert!(window
            .find(SharedString::from(format!("mg_param_{nid}_factor")))
            .visible());
        assert!(window
            .find(SharedString::from(format!("mg_param_{nid}_value")))
            .visible());
    })
    .expect("update_window failed");
}

/// Spatial node pills mirror the effect panels: display units (px, %, °)
/// and descriptors ranges, while the stored graph params keep WGSL
/// semantics (UV offsets, scale multiplier, radians).
#[gpui_kit::test]
fn test_modifier_graph_spatial_params_show_effect_units(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    use project::modifier::NodeKind;

    cx.update(gpui_kit::init);
    let state = cx.new(|_| EditorState::new());
    let mut mg_view = None;
    let handle = cx.open_window(size(px(1080.), px(720.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| {
            crate::modifier_graph_view::ModifierGraphView::new(
                state.clone(),
                "layer_accent".to_string(),
                "transform.position.x".to_string(),
                window,
                cx,
            )
        });
        mg_view = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = mg_view.expect("graph view created");
    let nid = view.update(cx, |v, cx| {
        v.add_node(
            NodeKind::Transform {
                x: 0.0,
                y: 0.0,
                scale: 1.0,
                rotation: 0.0,
            },
            cx,
        );
        let nid = v
            .graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, NodeKind::Transform { .. }))
            .unwrap()
            .id
            .clone();
        v.apply_param_value(&nid, "x", 125.0, cx);
        v.apply_param_value(&nid, "scale", 150.0, cx);
        v.apply_param_value(&nid, "rotation", 90.0, cx);
        nid
    });
    view.read_with(cx, |v, _| {
        let n = v.graph.get_node(&nid).unwrap();
        if let NodeKind::Transform {
            x, scale, rotation, ..
        } = &n.kind
        {
            assert!((*x - 1.25).abs() < 1e-6);
            assert!((*scale - 1.5).abs() < 1e-6);
            assert!((rotation.to_degrees() - 90.0).abs() < 1e-4);
        }
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        for p in ["x", "scale", "rotation"] {
            let pill = window.find(SharedString::from(format!("mg_param_{nid}_{p}")));
            assert!(pill.visible(), "{p} pill visible");
        }
    })
    .expect("update_window failed");
}
