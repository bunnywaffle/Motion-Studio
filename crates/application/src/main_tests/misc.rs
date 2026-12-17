// Split from main_tests.rs (shared helpers + uses stay in the parent).
use super::*;
use crate::state::EditorState;
use crate::AppView;
use gpui_kit::component::dock::{DockPlacement, PanelId};
use gpui_kit::component::{ActiveTheme, Root, Theme, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{px, size, Entity, SharedString, TestAppContext};
use project::Vec2;

#[gpui_kit::test]
fn test_app_bootstrap_and_window(cx: &mut TestAppContext) {
    let (root, _) = setup_test_window(cx);
    assert_eq!(cx.windows().len(), 1);
    cx.run_until_parked();
    root.read_with(cx, |_root, _cx| ());
}

#[gpui_kit::test]
fn test_dark_theme_tokens_contrast(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
        let theme = cx.theme();
        assert_eq!(theme.mode, ThemeMode::Dark);
        assert!(theme.background.l < 0.3);
        assert!(theme.foreground.l > 0.7);
    });
}

#[gpui_kit::test]
fn test_dock_layout_regions(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    app_view.read_with(cx, |view, cx| {
        let dock_entity = view.dock_area();
        let panels = view.panels();
        let project_id = PanelId::from(panels.project.entity_id());
        let comp_id = PanelId::from(panels.composition.entity_id());
        let properties_id = PanelId::from(panels.properties.entity_id());
        dock_entity.read_with(cx, |dock, cx| {
            // The three workspace columns are splits inside the Center
            // tree; the Bottom dock holds the Timeline (and the dockable
            // node graph) across the full window width.
            assert!(!dock.has_dock(DockPlacement::Left));
            assert!(!dock.has_dock(DockPlacement::Right));
            assert!(dock.has_dock(DockPlacement::Bottom));

            let center = dock.layout(DockPlacement::Center).expect("center tree");
            for id in [project_id, comp_id, properties_id] {
                assert!(center.find_panel_node(id).is_some(), "center column {id:?}");
            }
            assert!(dock.layout(DockPlacement::Bottom).is_some());

            // Verify docks are open
            assert!(dock.is_dock_open(DockPlacement::Bottom));

            // Verify docks are non-empty
            assert!(!dock.is_empty(DockPlacement::Center, cx));
            assert!(!dock.is_empty(DockPlacement::Bottom, cx));

            // Bottom dock keeps its 260px height; the side columns are
            // fixed-pixel splits inside the center tree.
            assert_eq!(dock.dock_size(DockPlacement::Bottom), Some(px(260.)));
        });
    });
}

#[gpui_kit::test]
fn test_dock_panel_attachments(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    app_view.read_with(cx, |view, cx| {
        let dock_entity = view.dock_area();
        let panels = view.panels();

        let project_id = PanelId::from(panels.project.entity_id());
        let comp_id = PanelId::from(panels.composition.entity_id());
        let properties_id = PanelId::from(panels.properties.entity_id());
        let effects_id = PanelId::from(panels.effects.entity_id());
        let timeline_id = PanelId::from(panels.timeline.entity_id());

        dock_entity.read_with(cx, |dock, cx| {
            let center = dock.layout(DockPlacement::Center).expect("center tree");
            // 1-4. Project, Composition, Properties and Effects are the
            // three center columns (left / middle / right tab group).
            for (id, name) in [
                (project_id, "project"),
                (comp_id, "composition"),
                (properties_id, "properties"),
                (effects_id, "effects"),
            ] {
                let view = dock.panel(id).expect("panel attached");
                assert_eq!(view.panel_name(cx), name);
                assert!(center.find_panel_node(id).is_some(), "{name} column");
            }

            // 5. Timeline panel is the Bottom dock's default tab (the
            // node graph opens beside it and can be dragged anywhere).
            let timeline_view = dock.panel(timeline_id).expect("timeline panel attached");
            assert_eq!(timeline_view.panel_name(cx), "timeline");
            assert!(dock
                .layout(DockPlacement::Bottom)
                .and_then(|tree| tree.find_panel_node(timeline_id))
                .is_some());
        });
    });
}

#[gpui_kit::test]
fn test_project_tabs_filter_and_grid_view(cx: &mut TestAppContext) {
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

    let _app_view = app_view_entity.expect("AppView created");

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Verify core Project Panel and its table container exist
        assert!(window.find("project_panel").visible());
        assert!(window.find("project_assets").visible());
        assert!(window.find("project_search_input").visible());

        // Check view toggles and sort buttons
        assert!(window.find("project_view_list").visible());
        assert!(window.find("project_view_grid").visible());
        assert!(window.find("project_sort_name").visible());
        assert!(window.find("project_sort_type").visible());
        assert!(window.find("project_sort_size").visible());
        assert!(window.find("project_sort_framerate").visible());

        // Active comp row is mounted
        assert!(window.find("project_comp_item_comp_main").visible());

        // Add solid button creates a solid item row
        assert!(window.find("add_solid_button").visible());
        window.click("add_solid_button", cx);
        window.render_frame(cx);

        // Switch to grid view and back to list view
        window.click("project_view_grid", cx);
        window.render_frame(cx);
        window.click("project_view_list", cx);
        window.render_frame(cx);
        assert!(window.find("project_comp_item_comp_main").visible());
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn test_dock_toggle_and_resize(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
    });

    let mut app_view_entity = None;
    let (_root, cx) = cx.add_window_view(|window, cx| {
        window.activate_window();
        window.set_window_title("Motion Compositor");
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });

    let app_view = app_view_entity.expect("AppView created");
    cx.run_until_parked();

    cx.update(|window, cx| {
        let dock_area = app_view.read(cx).dock_area().clone();
        dock_area.update(cx, |dock, cx| {
            // The Bottom dock is the movable/collapsible one now.
            dock.set_dock_size(DockPlacement::Bottom, px(320.), window, cx);
            assert_eq!(dock.dock_size(DockPlacement::Bottom), Some(px(320.)));

            dock.toggle_dock(DockPlacement::Bottom, window, cx);
            assert!(!dock.is_dock_open(DockPlacement::Bottom));

            dock.toggle_dock(DockPlacement::Bottom, window, cx);
            assert!(dock.is_dock_open(DockPlacement::Bottom));
        });
    });
}

#[gpui_kit::test]
fn test_dock_rendered_frame_and_panel_visibility(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
    });

    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        window.activate_window();
        window.set_window_title("Motion Compositor");
        let view = cx.new(|cx| AppView::new(window, cx));
        Root::new(view, window, cx)
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        // Verify AppView root rendered
        assert!(window.find("app_view").visible());

        // Verify dock panels rendered and visible by ID
        let project = window.find("project_panel");
        let comp = window.find("composition_panel");
        let properties = window.find("properties_panel");
        let timeline = window.find("timeline_panel");

        assert!(project.visible());
        assert!(comp.visible());
        assert!(properties.visible());
        assert!(timeline.visible());

        // Check sub-elements
        assert!(window.find("project_assets").visible());
        assert!(window.find("composition_viewer").visible());
        assert!(window.find("properties_inspector").visible());
        assert!(window.find("timeline").visible());

        // Spatial layout invariants:
        // Left dock (project) is left of center viewer
        assert!(project.bounds().right() <= comp.bounds().left());

        // Center viewer is left of right dock (properties)
        assert!(comp.bounds().right() <= properties.bounds().left());

        // Bottom dock (timeline) is placed below center viewer
        assert!(comp.bounds().bottom() <= timeline.bounds().top());
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn test_dock_panel_focus(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
    });

    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });

    let app_view = app_view_entity.expect("AppView created");

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        let (proj_f, comp_f, prop_f, eff_f, time_f) = app_view.read_with(cx, |view, cx| {
            (
                view.panels().project.read(cx).focus_handle().clone(),
                view.panels().composition.read(cx).focus_handle().clone(),
                view.panels().properties.read(cx).focus_handle().clone(),
                view.panels().effects.read(cx).focus_handle().clone(),
                view.panels().timeline.read(cx).focus_handle().clone(),
            )
        });

        // Focus project panel
        window.focus(&proj_f, cx);
        assert!(proj_f.is_focused(window));

        // Focus composition panel
        window.focus(&comp_f, cx);
        assert!(comp_f.is_focused(window));

        // Focus properties panel
        window.focus(&prop_f, cx);
        assert!(prop_f.is_focused(window));

        // Focus effects panel
        window.focus(&eff_f, cx);
        assert!(eff_f.is_focused(window));

        // Focus timeline panel
        window.focus(&time_f, cx);
        assert!(time_f.is_focused(window));

        // Verify focusing panels across tab switching in Right dock
        let dock_area = app_view.read(cx).dock_area().clone();
        let effects_id = PanelId::from(app_view.read(cx).panels().effects.entity_id());
        let properties_id = PanelId::from(app_view.read(cx).panels().properties.entity_id());

        // Switch to Effects tab, render frame, focus effects panel
        dock_area.update(cx, |dock, cx| {
            dock.select_panel(effects_id, window, cx);
        });
        window.render_frame(cx);
        window.focus(&eff_f, cx);
        assert!(eff_f.is_focused(window));

        // Switch back to Properties tab, render frame, focus properties panel
        dock_area.update(cx, |dock, cx| {
            dock.select_panel(properties_id, window, cx);
        });
        window.render_frame(cx);
        window.focus(&prop_f, cx);
        assert!(prop_f.is_focused(window));
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn test_dock_under_compact_window(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
    });

    // Edge case: Compact window dimensions (640x480)
    let handle = cx.open_window(size(px(640.), px(480.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        Root::new(view, window, cx)
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        assert!(window.find("app_view").visible());
        assert!(window.find("project_panel").visible());
        assert!(window.find("composition_panel").visible());
        assert!(window.find("properties_panel").visible());
        assert!(window.find("timeline_panel").visible());
    })
    .expect("compact window update failed");
}

#[gpui_kit::test]
fn test_panel_traits_and_metadata(cx: &mut TestAppContext) {
    use gpui_kit::component::dock::{BasePanel, Panel};

    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    app_view.read_with(cx, |view, cx| {
        let panels = view.panels();

        // 1. ProjectPanel
        panels.project.read_with(cx, |p, cx| {
            assert_eq!(p.panel_name(), "project");
            assert_eq!(p.tab_name(cx), Some("Project".into()));
            let _ = p.focus_handle().clone();
        });

        // 2. CompositionViewerPanel
        panels.composition.read_with(cx, |p, cx| {
            assert_eq!(p.panel_name(), "composition");
            assert_eq!(p.tab_name(cx), Some("Composition".into()));
            let _ = p.focus_handle().clone();
        });

        // 3. PropertiesPanel
        panels.properties.read_with(cx, |p, cx| {
            assert_eq!(p.panel_name(), "properties");
            assert_eq!(p.tab_name(cx), Some("Properties".into()));
            let _ = p.focus_handle().clone();
        });

        // 4. EffectsPanel
        panels.effects.read_with(cx, |p, cx| {
            assert_eq!(p.panel_name(), "effects");
            assert_eq!(p.tab_name(cx), Some("Effects".into()));
            let _ = p.focus_handle().clone();
        });

        // 5. TimelinePanel
        panels.timeline.read_with(cx, |p, cx| {
            assert_eq!(p.panel_name(), "timeline");
            assert_eq!(p.tab_name(cx), Some("Timeline".into()));
            let _ = p.focus_handle().clone();
        });
    });
}

#[gpui_kit::test]
fn test_all_five_panels_standalone_rendering(cx: &mut TestAppContext) {
    use crate::{
        CompositionViewerPanel, EffectsPanel, ProjectPanel, PropertiesPanel, TimelinePanel,
    };

    cx.update(gpui_kit::init);
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
    });

    // 1. ProjectPanel standalone
    let h_proj = cx.open_window(size(px(400.), px(400.)), |window, cx| {
        let p = cx.new(ProjectPanel::standalone);
        Root::new(p, window, cx)
    });
    cx.update_window(h_proj.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("project_panel").visible());
        assert!(window.find("project_assets").visible());
    })
    .unwrap();

    // 2. CompositionViewerPanel standalone
    let h_comp = cx.open_window(size(px(600.), px(400.)), |window, cx| {
        let p = cx.new(CompositionViewerPanel::standalone);
        Root::new(p, window, cx)
    });
    cx.update_window(h_comp.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("composition_panel").visible());
        assert!(window.find("composition_viewer").visible());
    })
    .unwrap();

    // 3. PropertiesPanel standalone
    let h_prop = cx.open_window(size(px(400.), px(400.)), |window, cx| {
        let p = cx.new(PropertiesPanel::standalone);
        Root::new(p, window, cx)
    });
    cx.update_window(h_prop.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("properties_panel").visible());
        assert!(window.find("properties_inspector").visible());
    })
    .unwrap();

    // 4. EffectsPanel standalone
    let h_eff = cx.open_window(size(px(400.), px(400.)), |window, cx| {
        let p = cx.new(EffectsPanel::new);
        Root::new(p, window, cx)
    });
    cx.update_window(h_eff.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("effects_panel").visible());
        assert!(window.find("effects_categories").visible());
    })
    .unwrap();

    // 5. TimelinePanel standalone
    let h_time = cx.open_window(size(px(800.), px(300.)), |window, cx| {
        let p = cx.new(TimelinePanel::standalone);
        Root::new(p, window, cx)
    });
    cx.update_window(h_time.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("timeline_panel").visible());
        assert!(window.find("timeline").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn test_presets_panel_lists_saved_presets(cx: &mut TestAppContext) {
    use crate::state::UserAnimationPreset;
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

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        let panels = app_view.read(cx).panels().clone();
        let presets_id = PanelId::from(panels.presets.entity_id());
        let effects_id = PanelId::from(panels.effects.entity_id());
        let dock_area = app_view.read(cx).dock_area().clone();
        dock_area.update(cx, |dock, cx| {
            assert!(dock.panel(effects_id).is_some(), "effects registered");
            assert!(dock.panel(presets_id).is_some(), "presets registered");
            dock.select_panel(presets_id, window, cx);
        });
        window.render_frame(cx);

        // Empty library shows the save hint.
        assert!(window.find("presets_empty_hint").visible());
        assert!(window.find("preset_builtin_0").visible());

        // A saved preset appears with apply / export / delete actions.
        let state = app_view.read(cx).state().clone();
        state.update(cx, |s, cx| {
            s.user_animation_presets.push(UserAnimationPreset {
                name: "Test Move".to_string(),
                tracks: Vec::new(),
            });
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("preset_apply_0").visible());
        assert!(window.find("preset_export_0").visible());
        assert!(window.find("preset_delete_0").visible());
        assert!(window.try_find("presets_empty_hint").is_none());
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn test_plugins_panel_lists_installed_and_ofx(cx: &mut TestAppContext) {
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

    cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);

            let panels = app_view.read(cx).panels().clone();
            let plugins_id = PanelId::from(panels.plugins.entity_id());
            let effects_id = PanelId::from(panels.effects.entity_id());
            let dock_area = app_view.read(cx).dock_area().clone();
            let state = app_view.read(cx).state().clone();
            // Isolate from whatever the developer has installed locally.
            state.update(cx, |s, cx| {
                s.installed_effects.clear();
                s.ofx_bundles.clear();
                s.plugins_rev += 1;
                cx.notify();
            });
            dock_area.update(cx, |dock, cx| {
                assert!(dock.panel(plugins_id).is_some(), "plugins registered");
                dock.select_panel(plugins_id, window, cx);
            });
            window.render_frame(cx);

            // Empty states on a fresh registry.
            assert!(window.find("plugins_panel").visible());
            assert!(window.find("plugins_effects_empty").visible());
            assert!(window.find("plugins_ofx_empty").visible());
            assert!(window.find("plugins_install_effect").visible());
            assert!(window.find("plugins_scan_ofx").visible());

            state.update(cx, |s, cx| {
                s.installed_effects.push(project::plugin::InstalledEffect {
                    file: "test-glow.fx".to_string(),
                    name: "Test Glow".to_string(),
                    category: "Stylize".to_string(),
                    description: "Unit test effect".to_string(),
                    source: "// @meta name=\"Test Glow\"\nvec4 effect(vec2 uv, vec4 color) { return color; }"
                        .to_string(),
                    enabled: true,
                });
                s.ofx_bundles.push(project::plugin::OfxBundle {
                    name: "Lens Flare".to_string(),
                    identifier: "com.example.lensflare".to_string(),
                    path: "C:/plugins/LensFlare.ofx".to_string(),
                });
                s.plugins_rev += 1;
                cx.notify();
            });
            window.render_frame(cx);

            assert!(window.find("plugin_effect_row_test-glow.fx").visible());
            assert!(window.find("plugin_effect_remove_test-glow.fx").visible());
            assert!(window.find("plugin_ofx_unsupported").visible());
            assert!(window.try_find("plugins_effects_empty").is_none());

            // The enabled package appears in the Effects browser and applies
            // as a Shader Lab effect named after the package.
            dock_area.update(cx, |dock, cx| dock.select_panel(effects_id, window, cx));
            window.render_frame(cx);
            assert!(window.find("installed_effect_item_test-glow.fx").visible());
            window.click("installed_effect_item_test-glow.fx", cx);

            let layer = state.read(cx).selected_layer().cloned().expect("selected layer");
            let applied = layer
                .effects
                .iter()
                .find(|e| e.name == "Test Glow")
                .expect("installed effect applied");
            assert!(matches!(
                applied.effect_type,
                project::EffectType::ShaderLab { .. }
            ));
        })
        .expect("update_window failed");
}

#[gpui_kit::test]
fn test_editor_state_initialization(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        assert_eq!(state.active_comp_id, "comp_main");
        let comp = state.active_composition().expect("active comp present");
        assert_eq!(comp.name, "Main Composition");
        assert_eq!(comp.width, 1920);
        assert_eq!(comp.height, 1080);
        assert_eq!(comp.layers.len(), 3);
        assert_eq!(state.selected_layer_id, Some("layer_accent".to_string()));
        assert_eq!(state.clock.current_frame(), 0);
        assert!(!state.is_playing);

        let eval_stack = state.evaluate_current_frame().expect("evaluate succeeded");
        assert_eq!(eval_stack.composition_id, "comp_main");
        assert!(eval_stack.render_count() >= 2);
    });
}

#[gpui_kit::test]
fn test_playback_transport_and_clock_stepping(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    // 1. Step forward and backward
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            assert_eq!(s.clock.current_frame(), 0);
            s.step_forward();
            assert_eq!(s.clock.current_frame(), 1);
            s.step_forward();
            assert_eq!(s.clock.current_frame(), 2);
            s.step_backward();
            assert_eq!(s.clock.current_frame(), 1);
            s.jump_to_end();
            assert_eq!(s.clock.current_frame(), 150);
            s.jump_to_start();
            assert_eq!(s.clock.current_frame(), 0);
            s.seek_frame(45);
            assert_eq!(s.clock.current_frame(), 45);
            cx.notify();
        });
    });

    // 2. Play / Pause state toggle
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            assert!(!s.is_playing);
            s.play();
            assert!(s.is_playing);
            s.pause();
            assert!(!s.is_playing);
            s.toggle_playback();
            assert!(s.is_playing);
            s.toggle_playback();
            assert!(!s.is_playing);
            cx.notify();
        });
    });
}

#[gpui_kit::test]
fn test_transform_mutation_and_evaluated_frame_update(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    // Check initial evaluated position
    let initial_pos = app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let eval = state.evaluate_current_frame().unwrap();
        let l = eval.get_layer("layer_accent").unwrap();
        l.transform.position
    });

    // Nudge position
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_accent".to_string()));
            s.nudge_position(50.0, -30.0);
            cx.notify();
        });
    });

    // Verify evaluated position reflects nudge
    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let eval = state.evaluate_current_frame().unwrap();
        let l = eval.get_layer("layer_accent").unwrap();
        assert_eq!(l.transform.position.x, initial_pos.x + 50.0);
        assert_eq!(l.transform.position.y, initial_pos.y - 30.0);
    });

    // Nudge scale, rotation, opacity
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.nudge_scale(20.0, 20.0);
            s.nudge_rotation(45.0);
            s.nudge_opacity(-25.0);
            cx.notify();
        });
    });

    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer("layer_accent").unwrap();
        assert_eq!(layer.opacity.value, 75.0);

        let eval = state.evaluate_current_frame().unwrap();
        let l = eval.get_layer("layer_accent").unwrap();
        assert_eq!(l.transform.rotation, 45.0);
        assert!((l.effective_opacity - 0.75).abs() < 1e-4);
    });
}

#[gpui_kit::test]
fn test_visibility_and_solo_toggles(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    // 1. Visibility toggle
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.toggle_layer_visibility("layer_accent");
            cx.notify();
        });
    });

    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer("layer_accent").unwrap();
        assert!(!layer.visible);

        let eval = state.evaluate_current_frame().unwrap();
        assert!(!eval.render_layers().iter().any(|l| l.id == "layer_accent"));
    });

    // Restore visibility
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.toggle_layer_visibility("layer_accent");
            cx.notify();
        });
    });

    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let eval = state.evaluate_current_frame().unwrap();
        assert!(eval.render_layers().iter().any(|l| l.id == "layer_accent"));
    });

    // 2. Solo toggle
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.toggle_layer_solo("layer_accent");
            cx.notify();
        });
    });

    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let eval = state.evaluate_current_frame().unwrap();
        assert!(eval.has_solo);
        // Only soloed layers are rendered
        for layer in eval.render_layers() {
            assert_eq!(layer.id, "layer_accent");
        }
    });
}

#[gpui_kit::test]
fn test_spacebar_action_playback_toggle(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });

    let app_view = app_view_entity.expect("AppView created");

    cx.update_window(handle.into(), |_, window, cx| {
        let focus_handle = app_view.read(cx).focus_handle().clone();
        window.focus(&focus_handle, cx);
        window.render_frame(cx);

        // Initially paused
        assert!(!app_view.read(cx).state().read(cx).is_playing);

        window.dispatch_keystroke(gpui_kit::Keystroke::parse("space").unwrap(), cx);
    })
    .expect("update_window failed");

    cx.run_until_parked();
    assert!(app_view.read_with(cx, |view, cx| view.state().read(cx).is_playing));

    cx.update_window(handle.into(), |_, window, cx| {
        // Dispatch spacebar keystroke again to pause
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("space").unwrap(), cx);
    })
    .expect("update_window failed");

    cx.run_until_parked();
    assert!(!app_view.read_with(cx, |view, cx| view.state().read(cx).is_playing));
}

#[test]
fn test_canvas_scale_includes_zoom() {
    // Regression: drag handlers recomputed a zoom-less fit, offsetting
    // mask commits by 1/zoom. Render, overlay, and drags share this.
    let viewport = Some((512.0, 288.0));
    let base = crate::panels::canvas_scale(viewport, None, 1920.0, 1080.0);
    let zoomed = crate::panels::canvas_scale(viewport, Some(2.0), 1920.0, 1080.0);
    assert!((zoomed - base * 2.0).abs() < 1e-5, "{base} {zoomed}");
}

#[gpui_kit::test]
fn test_add_solid_centers_in_composition_and_unique_ids(cx: &mut TestAppContext) {
    use project::Color;

    cx.update(gpui_kit::init);
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    // Add 1st solid
    let id1 = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            let id = s
                .add_solid_layer("Centered Red", Color::RED, 600, 400)
                .expect("added 1st solid");
            cx.notify();
            id
        })
    });

    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let comp = state.active_composition().unwrap();
        let l = comp.get_layer(&id1).unwrap();

        // Layer should be centered in composition: (0, 0)
        assert_eq!(l.transform.position.value.x, 0.0);
        assert_eq!(l.transform.position.value.y, 0.0);
        // Anchor point should be center of 600x400: (300, 200)
        assert_eq!(l.transform.anchor_point.value.x, 300.0);
        assert_eq!(l.transform.anchor_point.value.y, 200.0);
    });

    // Add 2nd solid: verify distinct unique ID
    let id2 = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            let id = s
                .add_solid_layer("Centered Blue", Color::BLUE, 400, 400)
                .expect("added 2nd solid");
            cx.notify();
            id
        })
    });

    assert_ne!(id1, id2);
    app_view.read_with(cx, |view, cx| {
        let state = view.state().read(cx);
        let comp = state.active_composition().unwrap();
        assert!(comp.get_layer(&id1).is_some());
        assert!(comp.get_layer(&id2).is_some());
        assert_eq!(comp.layers.len(), 5);
    });
}

#[test]
fn test_user_animation_preset_capture_and_apply() {
    use crate::state::UserAnimationPreset;
    use project::{Keyframe, TimeCode};

    let mut s = EditorState::blank();
    let src = s
        .add_solid_layer("Src", project::Color::WHITE, 0, 0)
        .expect("src layer");
    let dst = s
        .add_solid_layer("Dst", project::Color::WHITE, 0, 0)
        .expect("dst layer");
    let fps = s.active_composition().expect("comp").frame_rate;
    {
        let comp = s.active_composition_mut().expect("comp");
        let l = comp.get_layer_mut(&src).expect("src");
        l.transform.position.add_keyframe(Keyframe::new(
            TimeCode::from_seconds(0.0, fps),
            Vec2::new(10.0, 20.0),
        ));
        l.transform.position.add_keyframe(Keyframe::new(
            TimeCode::from_seconds(1.0, fps),
            Vec2::new(110.0, 220.0),
        ));
        l.opacity
            .add_keyframe(Keyframe::new(TimeCode::from_seconds(0.0, fps), 0.0));
        l.opacity
            .add_keyframe(Keyframe::new(TimeCode::from_seconds(1.0, fps), 100.0));
    }

    let preset = {
        let comp = s.active_composition().expect("comp");
        UserAnimationPreset::capture(comp.get_layer(&src).expect("src"), "Move & Fade")
    };
    assert_eq!(preset.tracks.len(), 2, "position + opacity captured");

    // An unanimated layer captures nothing.
    let empty = {
        let comp = s.active_composition().expect("comp");
        UserAnimationPreset::capture(comp.get_layer(&dst).expect("dst"), "Empty")
    };
    assert!(empty.tracks.is_empty());

    s.user_animation_presets = vec![preset];
    assert!(s.apply_user_preset(&dst, 0));

    let dstl = s
        .active_composition()
        .expect("comp")
        .get_layer(&dst)
        .expect("dst");
    assert_eq!(dstl.transform.position.keyframes().len(), 2);
    assert_eq!(dstl.opacity.keyframes().len(), 2);
    assert_eq!(dstl.transform.position.keyframes()[1].value.x, 110.0);
    // Properties absent from the preset are left untouched.
    assert!(!dstl.transform.scale.is_animated());

    // Out-of-range index is a no-op.
    assert!(!s.apply_user_preset(&dst, 99));
}

#[test]
fn test_user_animation_preset_disk_roundtrip() {
    use crate::state::{load_presets_from, save_presets_to, PresetTrack, UserAnimationPreset};
    use project::{Keyframe, TimeCode};

    let dir = std::env::temp_dir().join("motion_studio_preset_test");
    let path = dir.join("animation_presets.json");
    let _ = std::fs::remove_file(&path);

    let preset = UserAnimationPreset {
        name: "Spin Fade".to_string(),
        tracks: vec![PresetTrack::F32 {
            path: "opacity".to_string(),
            keyframes: vec![
                Keyframe::new(TimeCode::from_seconds(0.0, 30.0), 0.0f32),
                Keyframe::new(TimeCode::from_seconds(0.5, 30.0), 100.0f32),
            ],
        }],
    };

    save_presets_to(&path, std::slice::from_ref(&preset)).expect("save presets");
    let loaded = load_presets_from(&path);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].name, "Spin Fade");
    match &loaded[0].tracks[0] {
        PresetTrack::F32 { path, keyframes } => {
            assert_eq!(path, "opacity");
            assert_eq!(keyframes.len(), 2);
            assert_eq!(keyframes[1].value, 100.0);
        }
        other => panic!("expected F32 track, got {other:?}"),
    }

    let _ = std::fs::remove_file(&path);
}

#[test]
fn test_user_animation_preset_single_export_roundtrip() {
    use crate::state::{PresetTrack, UserAnimationPreset};
    use project::{Keyframe, TimeCode};

    // The Presets panel exports one preset object per file: it must
    // deserialize back bit-identical.
    let preset = UserAnimationPreset {
        name: "Spin Fade".to_string(),
        tracks: vec![PresetTrack::F32 {
            path: "opacity".to_string(),
            keyframes: vec![
                Keyframe::new(TimeCode::from_seconds(0.0, 30.0), 0.0f32),
                Keyframe::new(TimeCode::from_seconds(0.5, 30.0), 100.0f32),
            ],
        }],
    };
    let text = serde_json::to_string_pretty(&preset).expect("export preset");
    let back: UserAnimationPreset = serde_json::from_str(&text).expect("reimport preset");
    assert_eq!(back.name, "Spin Fade");
    assert_eq!(back.tracks.len(), 1);
    match &back.tracks[0] {
        PresetTrack::F32 { path, keyframes } => {
            assert_eq!(path, "opacity");
            assert_eq!(keyframes.len(), 2);
            assert_eq!(keyframes[1].value, 100.0);
        }
        other => panic!("expected F32 track, got {other:?}"),
    }
}

#[gpui_kit::test]
fn test_pen_tool_settings_modes_and_trim_button(cx: &mut TestAppContext) {
    use crate::state::{EditorTool, PathDrawMode};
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
    // Draw a path to trim later, then open Tool Settings with Pen.
    let pid = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.tool_path_mode = PathDrawMode::Both;
            let id = s
                .pen_press_at(project::Vec2::new(50.0, 50.0), None)
                .unwrap();
            s.pen_press_at(project::Vec2::new(150.0, 60.0), None)
                .unwrap();
            s.select_layer(None);
            s.active_tool = EditorTool::Pen;
            cx.notify();
            id
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("tool_path_mode_stroke", cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        assert_eq!(view.state().read(cx).tool_path_mode, PathDrawMode::Stroke);
    });
    // Select the path: trim shortcut appears and attaches the effect.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some(pid.clone()));
            cx.notify();
        });
    });
    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        assert_eq!(s.selected_layer_id, Some(pid.clone()));
        assert!(matches!(
            &s.selected_layer().unwrap().source,
            project::LayerSource::Shape { .. }
        ));
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("shape_trim_path_add").visible());
        window.click("shape_trim_path_add", cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let comp = s.active_composition().unwrap();
        let l = comp.get_layer(&pid).unwrap();
        assert!(
            l.effects
                .iter()
                .any(|e| matches!(e.effect_type, project::EffectType::TrimPath { .. })),
            "trim button must attach TrimPath"
        );
    });
}

#[test]
fn test_sample_media_generators() {
    use crate::state::EditorState;
    use project::LayerSource;

    let mut state = EditorState::new();
    let initial_layer_count = state.active_composition().unwrap().layers.len();

    // 1. Generate and import sample image
    let img_layer_id = state
        .import_sample_image()
        .expect("sample image created and imported");
    assert_eq!(
        state.active_composition().unwrap().layers.len(),
        initial_layer_count + 1
    );
    let img_layer = state
        .active_composition()
        .unwrap()
        .get_layer(&img_layer_id)
        .unwrap();
    assert!(matches!(img_layer.source, LayerSource::Image { .. }));

    // 2. Generate and import sample video
    let vid_layer_id = state
        .import_sample_video()
        .expect("sample video created and imported");
    assert_eq!(
        state.active_composition().unwrap().layers.len(),
        initial_layer_count + 2
    );
    let vid_layer = state
        .active_composition()
        .unwrap()
        .get_layer(&vid_layer_id)
        .unwrap();
    assert!(matches!(vid_layer.source, LayerSource::Video { .. }));
}

#[gpui_kit::test]
fn test_property_scrubbing_delta(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let state_entity = cx.new(|_| crate::state::EditorState::new());
    let panel_entity = cx.new(|cx| crate::panels::PropertiesPanel::new(state_entity.clone(), cx));

    // Select background layer
    state_entity.update(cx, |s, cx| {
        s.select_layer(Some("layer_bg".to_string()));
        cx.notify();
    });

    let initial_pos = state_entity.read_with(cx, |s, _| {
        s.selected_layer().unwrap().transform.position.value
    });
    let initial_rot = state_entity.read_with(cx, |s, _| {
        s.selected_layer().unwrap().transform.rotation.value
    });

    // Apply scrub delta dx = +20.0 to pos_x
    panel_entity.update(cx, |panel, cx| {
        panel.apply_scrub_delta("pos_x", 20.0, cx);
    });

    let updated_pos = state_entity.read_with(cx, |s, _| {
        s.selected_layer().unwrap().transform.position.value
    });
    assert_eq!(updated_pos.x, initial_pos.x + 20.0);

    // Apply scrub delta dx = -10.0 to rotation
    panel_entity.update(cx, |panel, cx| {
        panel.apply_scrub_delta("rotation", -10.0, cx);
    });

    let updated_rot = state_entity.read_with(cx, |s, _| {
        s.selected_layer().unwrap().transform.rotation.value
    });
    assert_eq!(updated_rot, initial_rot - 5.0);
}

#[gpui_kit::test]
fn test_lane_marquee_selects_prop_range_and_escape_clears(cx: &mut TestAppContext) {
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
    // Lanes mode, accent expanded with Transform twirled down.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_accent".to_string()));
            cx.notify();
        });
        view.panels().timeline.update(cx, |tl, cx| {
            tl.toggle_layer_expanded("layer_accent");
            tl.toggle_group_expanded("layer_accent:transform");
            cx.notify();
        });
    });
    // Drag across the position lane: catches the 2s + 4s keys only.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let bounds = window
            .find("tl_lane_layer_accent_transform_position")
            .bounds();
        let w = bounds.size.width / px(1.0);
        let h = bounds.size.height / px(1.0);
        let from = bounds.origin + point(px(w * 0.3), px(h * 0.5));
        let to = bounds.origin + point(px(w * 0.9), px(h * 0.5));
        window.drag(from, to, cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    let sel = app_view.read_with(cx, |view, cx| {
        view.panels().timeline.read(cx).graph_sel_keys.clone()
    });
    assert_eq!(sel.len(), 2, "lane range must catch 2s + 4s: {sel:?}");
    assert!(sel
        .iter()
        .all(|s| s.0 == "layer_accent" && s.1 == "transform.position"));
    // Escape clears without touching keys.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("escape", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert!(app_view.read_with(cx, |view, cx| {
        view.panels().timeline.read(cx).graph_sel_keys.is_empty()
    }));
    assert_eq!(
        app_view.read_with(cx, |view, cx| {
            view.state()
                .read(cx)
                .graph_key_times("layer_accent", "transform.position.x")
                .len()
        }),
        3
    );
}

#[gpui_kit::test]
fn test_warp_lattice_overlay_drags_and_resets_pins(cx: &mut TestAppContext) {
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
    // Warp on the accent solid; selecting it shows the lattice.
    let warp_id = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            s.select_layer(Some("layer_accent".to_string()));
            s.add_effect_to_selected_layer(project::EffectType::warp(0.0, 1.0))
                .unwrap()
        })
    });
    let pin_id = SharedString::from(format!("warp_pin_layer_accent_{warp_id}_0"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(pin_id.clone()).visible());
        // Drag the top-left pin right: its x offset must follow.
        let from = window.find(pin_id.clone()).bounds().center();
        window.drag(from, from + point(px(60.0), px(0.0)), cx);
    })
    .expect("update_window failed");
    let (dx, dy) = app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let layer = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap();
        let eff = layer.get_effect(&warp_id).unwrap();
        match &eff.effect_type {
            project::EffectType::Warp { pins, .. } => {
                let p = pins[0];
                (p.dx, p.dy)
            }
            _ => panic!("expected warp"),
        }
    });
    assert!(dx > 1.0, "pin follows rightward drag: dx={dx}");
    assert!(dy.abs() < dx.abs(), "flat drag stays flat: dx={dx} dy={dy}");
    // Right-click resets that pin to identity.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.right_click(pin_id.clone(), cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let layer = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap();
        let eff = layer.get_effect(&warp_id).unwrap();
        match &eff.effect_type {
            project::EffectType::Warp { pins, .. } => {
                assert!(pins[0].is_identity(), "right-click resets the pin");
            }
            _ => panic!("expected warp"),
        }
    });
}

#[gpui_kit::test]
fn test_corner_pin_overlay_drags_and_resets_corners(cx: &mut TestAppContext) {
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
    // CornerPin on the accent solid; selecting it shows the quad.
    let pin_id = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            s.select_layer(Some("layer_accent".to_string()));
            s.add_effect_to_selected_layer(project::EffectType::Stock {
                plugin: project::StockPlugin::CornerPin,
                params: project::EffectType::stock_params(project::StockPlugin::CornerPin),
                colors: project::EffectType::stock_colors(project::StockPlugin::CornerPin),
            })
            .unwrap()
        })
    });
    let dot_id = SharedString::from(format!("corner_pin_layer_accent_{pin_id}_2"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(dot_id.clone()).visible());
        // Clicking the dot must not steal selection to an underlying
        // layer (the dot can sit just outside its own layer's box).
        window.click(dot_id.clone(), cx);
        app_view.read_with(cx, |view, cx| {
            assert_eq!(
                view.state().read(cx).selected_layer_id.as_deref(),
                Some("layer_accent")
            );
        });
        // Drag the lower-right corner left: lr_x must shrink.
        let from = window.find(dot_id.clone()).bounds().center();
        window.drag(from, from + point(px(-60.0), px(0.0)), cx);
    })
    .expect("update_window failed");
    let lrx = app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let layer = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap();
        let eff = layer.get_effect(&pin_id).unwrap();
        eff.get_param_property("lr_x").unwrap().value
    });
    assert!(lrx < 1.0, "corner follows leftward drag: lr_x={lrx}");
    // Right-click resets that corner to identity.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.right_click(dot_id.clone(), cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let layer = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap();
        let eff = layer.get_effect(&pin_id).unwrap();
        assert_eq!(eff.get_param_property("lr_x").unwrap().value, 1.0);
        assert_eq!(eff.get_param_property("lr_y").unwrap().value, 1.0);
    });
}

#[gpui_kit::test]
fn test_puppet_overlay_drags_and_deletes_pins(cx: &mut TestAppContext) {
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
    // Puppet on the accent solid with one centered pin.
    let puppet_id = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            s.select_layer(Some("layer_accent".to_string()));
            let fx = s
                .add_effect_to_selected_layer(project::EffectType::puppet())
                .unwrap();
            s.add_puppet_pin("layer_accent", &fx, 150.0, 150.0).unwrap();
            fx
        })
    });
    let pin_id = SharedString::from(format!("puppet_pin_layer_accent_{puppet_id}_0"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(pin_id.clone()).visible());
        // Drag the pin right: its x offset must follow.
        let from = window.find(pin_id.clone()).bounds().center();
        window.drag(from, from + point(px(60.0), px(0.0)), cx);
    })
    .expect("update_window failed");
    let (dx, dy) = app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let layer = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap();
        let eff = layer.get_effect(&puppet_id).unwrap();
        match &eff.effect_type {
            project::EffectType::Puppet { pins, .. } => (pins[0].dx.value, pins[0].dy.value),
            _ => panic!("expected puppet"),
        }
    });
    assert!(dx > 1.0, "pin follows rightward drag: dx={dx}");
    assert!(dy.abs() < dx.abs(), "flat drag stays flat: dx={dx} dy={dy}");
    // Drag state fully releases (no stuck gesture leaks into later presses).
    app_view.read_with(cx, |view, cx| {
        view.panels().viewer.read_with(cx, |v, _| {
            assert!(v.puppet_drag.is_none());
            assert!(v.warp_drag.is_none());
            assert!(!v.is_dragging_canvas);
            assert!(!view.state().read(cx).preview_fast);
        })
    });
    // Right-click deletes the pin.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.right_click(pin_id.clone(), cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let layer = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap();
        let eff = layer.get_effect(&puppet_id).unwrap();
        match &eff.effect_type {
            project::EffectType::Puppet { pins, .. } => {
                assert!(pins.is_empty(), "right-click deletes the pin");
            }
            _ => panic!("expected puppet"),
        }
    });
    // Double-click placement through the panel entry point (the same
    // logic the canvas press handler uses): first press arms, second
    // places on the picked puppet layer; elsewhere only re-arms.
    let (first, second) = app_view.update(cx, |view, cx| {
        view.panels().viewer.update(cx, |p, cx| {
            let first = p.puppet_double_click_at(-200.0, 0.0, 500.0, 300.0, cx);
            let second = p.puppet_double_click_at(-200.0, 0.0, 500.0, 300.0, cx);
            (first, second)
        })
    });
    assert!(!first, "first press only arms");
    assert!(second, "second press places the pin");
    let third = app_view.update(cx, |view, cx| {
        view.panels().viewer.update(cx, |p, cx| {
            p.puppet_double_click_at(900.0, 500.0, 100.0, 100.0, cx)
        })
    });
    assert!(!third, "press elsewhere only re-arms");
    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let layer = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap();
        let eff = layer.get_effect(&puppet_id).unwrap();
        match &eff.effect_type {
            project::EffectType::Puppet { pins, .. } => {
                assert_eq!(pins.len(), 1, "double-click adds a pin");
            }
            _ => panic!("expected puppet"),
        }
    });
}

#[gpui_kit::test]
fn test_puppet_empty_state_shows_ghost_and_hint(cx: &mut TestAppContext) {
    // No pins: the overlay shows a ghost add-dot and the effect card
    // shows a placement hint, so the tool is never a blank panel.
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
    let puppet_id = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            s.select_layer(Some("layer_accent".to_string()));
            s.add_effect_to_selected_layer(project::EffectType::puppet())
                .unwrap()
        })
    });
    let ghost_id = SharedString::from(format!("puppet_add_layer_accent_{puppet_id}"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(ghost_id.clone()).visible());
        window.click(ghost_id.clone(), cx);
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let layer = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap();
        let eff = layer.get_effect(&puppet_id).unwrap();
        match &eff.effect_type {
            project::EffectType::Puppet { pins, .. } => {
                assert_eq!(pins.len(), 1, "ghost click materializes a pin");
                assert!((pins[0].x - 150.0).abs() < 1.0 && (pins[0].y - 150.0).abs() < 1.0);
            }
            _ => panic!("expected puppet"),
        }
    });
    // Effect card carries the placement hint (scroll it into view).
    let disc_id = SharedString::from(format!("effect_disclosure_{puppet_id}"));
    let hint_id = SharedString::from(format!("puppet_hint_{puppet_id}"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        for _ in 0..8 {
            window.scroll(
                "properties_inspector",
                gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-400.))),
                cx,
            );
            window.render_frame(cx);
            if window
                .try_find(disc_id.clone())
                .map(|e| e.visible())
                .unwrap_or(false)
            {
                break;
            }
        }
        assert!(window.find(disc_id.clone()).visible());
        // Cards start expanded: the placement hint renders without toggling.
        assert!(window.find(hint_id.clone()).visible());
    })
    .expect("update_window failed");
}

#[test]
fn test_canonical_modifier_path_folds_aliases() {
    use crate::state::EditorState;
    // Text scrub keys (with and without the :mult suffix).
    assert_eq!(
        EditorState::canonical_modifier_path("text_tracking:50"),
        "text.tracking"
    );
    assert_eq!(
        EditorState::canonical_modifier_path("text_leading"),
        "text.leading"
    );
    assert_eq!(
        EditorState::canonical_modifier_path("font_size"),
        "text.font_size"
    );
    assert_eq!(
        EditorState::canonical_modifier_path("text.tracking"),
        "text.tracking"
    );
    // Mask keys: the inspector's layer-qualified form folds to the
    // timeline's `mask:{mask}:{param}` dialect.
    assert_eq!(
        EditorState::canonical_modifier_path("mask:L1:M1:feather:50"),
        "mask:M1:feather"
    );
    assert_eq!(
        EditorState::canonical_modifier_path("mask:M1:opacity"),
        "mask:M1:opacity"
    );
    // Effect scrub keys fold to `effect:`.
    assert_eq!(
        EditorState::canonical_modifier_path("fx:e1:radius"),
        "effect:e1:radius"
    );
    assert_eq!(
        EditorState::canonical_modifier_path("effect:e1:radius"),
        "effect:e1:radius"
    );
    // Shape + transform aliases still fold.
    assert_eq!(
        EditorState::canonical_modifier_path("rect_w"),
        "shape.rect_width"
    );
    assert_eq!(
        EditorState::canonical_modifier_path("pos_x"),
        "transform.position.x"
    );
    // Graph roundtrip through an alias lands on canonical storage.
    let mut state = EditorState::new();
    let rid = state
        .add_rectangle_shape_layer(200.0, 100.0, None)
        .expect("rect");
    let graph = project::modifier::ModifierGraph::default();
    state.set_layer_modifier_graph(&rid, "ellipse_sw", graph.clone());
    assert!(state
        .get_layer_modifier_graph(&rid, "shape.ellipse_rx")
        .is_some());
}

#[gpui_kit::test]
fn test_null_gizmo_color_row_and_editor(cx: &mut TestAppContext) {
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

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        // Select the properties right-dock tab; create + select a null.
        let panels = app_view.read(cx).panels().clone();
        let props_id = PanelId::from(panels.properties.entity_id());
        let dock_area = app_view.read(cx).dock_area().clone();
        dock_area.update(cx, |dock, cx| {
            dock.select_panel(props_id, window, cx);
        });
        let state = app_view.read(cx).state().clone();
        state.update(cx, |s, cx| {
            let nid = s.add_null_layer(None).expect("null");
            s.select_layer(Some(nid));
            cx.notify();
        });
        window.render_frame(cx);

        // The Gizmo Color row mounts with its edit toggle.
        assert!(window.find("fx_wheel_btn_gizmo_color_null_gizmo").visible());
        // Only the Rotate gizmo grows the orbit handle: the default
        // Arrow null must not have one, switching to Rotate shows it.
        let lid = state
            .read(cx)
            .selected_layer_id
            .as_ref()
            .cloned()
            .expect("null selected");
        assert!(
            window
                .try_find(SharedString::from(format!("null_rotate_{}", lid)))
                .is_none(),
            "no orbit handle on the Arrow gizmo"
        );
        state.update(cx, |s, _| {
            s.set_null_gizmo(&lid, project::NullGizmo::Rotate)
                .expect("rotate gizmo");
        });
        window.render_frame(cx);
        let rotate_id = format!("null_rotate_{}", lid);
        assert!(
            window.find(SharedString::from(rotate_id)).visible(),
            "rotate handle on Rotate gizmo"
        );
    })
    .expect("update_window failed");
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("fx_wheel_btn_gizmo_color_null_gizmo", cx);
    })
    .expect("update_window failed");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Expanding reveals the editor; the HEX tab shows the hex field.
        assert!(window.find("fx_gizmo_color_null_gizmo_tab_hex").visible());
        window.click("fx_gizmo_color_null_gizmo_tab_hex", cx);
    })
    .expect("update_window failed");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Mounted + hex mode active (empty scroll may clip visibility).
        assert!(window
            .try_find("fx_gizmo_color_null_gizmo_hex_input")
            .is_some());
    })
    .expect("update_window failed");
}

#[test]
fn test_inner_rim_color_roundtrip() {
    use crate::state::EditorState;
    let mut state = EditorState::new();
    let rid = state
        .add_rectangle_shape_layer(200.0, 100.0, None)
        .expect("rect");
    for (ctor, field) in [
        (
            project::EffectType::inner_glow(40.0, 75.0, project::Color::WHITE),
            "inner",
        ),
        (
            project::EffectType::rim_light(135.0, 30.0, project::Color::WHITE, 80.0),
            "rim",
        ),
    ] {
        let eid = state.add_effect_to_selected_layer(ctor).expect("add fx");
        state
            .set_effect_color(&rid, &eid, "color", project::Color::rgb(1.0, 0.2, 0.1))
            .expect("set color");
        let back = state
            .active_composition()
            .unwrap()
            .get_layer(&rid)
            .unwrap()
            .get_effect(&eid)
            .unwrap()
            .get_color_property("color")
            .expect(field);
        assert!(
            (back.r - 1.0).abs() < 1e-5 && (back.g - 0.2).abs() < 1e-5,
            "{field} color must roundtrip"
        );
    }
}

#[test]
fn test_match_color_samples_reference_and_grades() {
    use compositor::{LayerStackEvaluator, SceneGraph};
    use project::{Color, Composition, Effect, EffectType, Layer, Project, TimeCode};
    use std::collections::HashMap;

    let mut project = Project::new("p", "Proj");
    let tc = TimeCode::from_frames(0, 30.0);
    let tc_end = TimeCode::from_frames(150, 30.0);
    let mut comp = Composition::new("c", "Comp", 100, 100, 30.0, tc_end);
    // Warm dark-red reference; neutral gray source.
    let ref_layer = Layer::solid(
        "ref",
        "Ref",
        Color::rgb(0.5, 0.08, 0.05),
        100,
        100,
        tc,
        tc_end,
    );
    let mut src = Layer::solid(
        "src",
        "Src",
        Color::rgb(0.5, 0.5, 0.5),
        100,
        100,
        tc,
        tc_end,
    );
    src.effects.push(Effect {
        id: "m1".to_string(),
        name: "Match Color".to_string(),
        enabled: true,
        effect_type: EffectType::MatchColor {
            reference_layer: "ref".to_string(),
            amount: project::Property::new("Amount", 100.0),
        },
    });
    comp.add_layer(ref_layer).unwrap();
    comp.add_layer(src).unwrap();
    project.add_composition(comp).unwrap();
    let graph = SceneGraph::from_project(&project, "c").unwrap();
    let stack = LayerStackEvaluator::new().evaluate(&graph, &tc);
    let src_eval = stack.get_layer("src").unwrap();
    let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
    let filled = crate::raster::resolve_match_stats(src_eval, &src_eval.effects, &stack, &assets)
        .expect("match effect must fill");
    let zones = match &filled[0].effect_type {
        compositor::EvaluatedEffectType::MatchColor {
            ref_mid, src_mid, ..
        } => (*ref_mid, *src_mid),
        _ => panic!("expected match"),
    };
    // Reference mid must read warm red; source mid neutral gray.
    assert!(
        zones.0.r > 0.4 && zones.0.g < 0.2,
        "ref zones must sample warm red"
    );
    assert!((zones.1.r - 0.5).abs() < 0.05, "src zones must sample gray");
    // And the grade must pull gray toward warm red.
    let mut buf = crate::raster::FloatBuf::clear(16, 16);
    for p in buf.px.iter_mut() {
        *p = crate::raster::Px {
            r: 0.5,
            g: 0.5,
            b: 0.5,
            a: 1.0,
        };
    }
    let refz = crate::raster::ZoneAvgs {
        shadow: [zones.0.r, zones.0.g, zones.0.b],
        mid: [zones.0.r, zones.0.g, zones.0.b],
        high: [zones.0.r, zones.0.g, zones.0.b],
    };
    let srcz = crate::raster::ZoneAvgs {
        shadow: [0.5, 0.5, 0.5],
        mid: [0.5, 0.5, 0.5],
        high: [0.5, 0.5, 0.5],
    };
    crate::raster::apply_match_grade(&mut buf, &refz, &srcz, 100.0, false);
    assert!(
        buf.px[0].r > buf.px[0].b + 0.1,
        "grade must warm the gray toward red"
    );
}

#[test]
fn test_checkpoint_suppression_during_gestures() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    let rid = state
        .add_rectangle_shape_layer(200.0, 100.0, None)
        .expect("rect");
    // Suppressed (color drag packets): commits leave no undo steps, so
    // one undo reverts the layer add itself.
    state.suppress_checkpoint = true;
    state
        .set_layer_shape_fill(&rid, project::Color::RED)
        .expect("fill");
    state
        .set_layer_shape_fill(&rid, project::Color::BLUE)
        .expect("fill");
    state.suppress_checkpoint = false;
    assert!(state.undo());
    assert!(state
        .active_composition()
        .unwrap()
        .get_layer(&rid)
        .is_none());
    // Released: normal checkpointing resumes with one step per commit.
    let rid2 = state
        .add_rectangle_shape_layer(200.0, 100.0, None)
        .expect("rect");
    state
        .set_layer_shape_fill(&rid2, project::Color::WHITE)
        .expect("fill");
    assert!(state.undo());
    let layer = state
        .active_composition()
        .unwrap()
        .get_layer(&rid2)
        .unwrap()
        .clone();
    match layer.source {
        project::LayerSource::Shape {
            shape_type: project::ShapeType::Rectangle { fill, .. },
        } => {
            assert_ne!(
                fill.value,
                project::Color::WHITE,
                "undo must revert the fill"
            );
        }
        _ => panic!("expected rectangle"),
    }
}

#[test]
fn test_dropdown_anchor_sits_above_button() {
    // Popup origins are computed from the button position (the old
    // code pinned both popups to a fixed window corner).
    use crate::panels::dropdown_above;
    // Button near the bottom bar: popup opens directly above it.
    assert_eq!(dropdown_above(1280.0, Some((500.0, 850.0))), (500.0, 442.0));
    // Clamped inside narrow windows and short heights.
    assert_eq!(dropdown_above(300.0, Some((290.0, 850.0))), (84.0, 442.0));
    assert_eq!(dropdown_above(1280.0, Some((500.0, 100.0))), (500.0, 8.0));
}

#[gpui_kit::test]
fn test_easing_buttons_cache_popup_anchors(cx: &mut TestAppContext) {
    // The bottom-bar buttons report their origins every frame, which
    // is what the popups anchor to (deferred overlays don't register
    // in test snapshots, so pin the inputs instead of the popup).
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
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert!(app_view.read_with(cx, |view, cx| {
        let tl = view.panels().timeline.read(cx);
        // Bottom-bar buttons sit low in a 900px window; popups open
        // ~400px above them.
        tl.ease_btn_pos.is_some_and(|(_, y)| y > 500.0)
            && tl.anim_btn_pos.is_some_and(|(_, y)| y > 500.0)
    }));
}

#[gpui_kit::test]
fn test_menubar_buttons_cache_anchor_bounds(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("render failed");
    cx.run_until_parked();
    assert!(app_view.read_with(cx, |view, _cx| {
        let pos = &view.menu_button_pos;
        // All six buttons measured; File sits right of the brand pill.
        pos.len() == 6
            && pos
                .values()
                .all(|(x, y)| *x > 100.0 && *y > 20.0 && *y < 40.0)
    }));
}

#[gpui_kit::test]
fn test_tangent_handle_press_ignores_plot_background(cx: &mut TestAppContext) {
    // Grabbing a tangent handle must not seek the playhead or arm a
    // marquee: the handle bubbles through the plot background handler,
    // which used to treat every press as seek + marquee start.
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
    let t0 = app_view.read_with(cx, |view, cx| {
        view.state().read(cx).clock.position_seconds()
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let snap = window.find("graph_tan_layer_accent_transform_position_x_2000_out");
        assert!(snap.visible());
        window.click("graph_tan_layer_accent_transform_position_x_2000_out", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert!(
        app_view.read_with(cx, |view, cx| {
            (view.state().read(cx).clock.position_seconds() - t0).abs() < 1e-9
        }),
        "handle press must not seek"
    );
    assert!(
        app_view.read_with(cx, |view, cx| {
            let tl = view.panels().timeline.read(cx);
            tl.graph_marquee.is_none() && tl.graph_sel_keys.is_empty()
        }),
        "handle press must not marquee or select"
    );
}

#[gpui_kit::test]
fn test_path_fill_row_renders_and_rasterizes(cx: &mut TestAppContext) {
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
    // Pen paths share the same Fill row as rectangles now.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            let comp = s.active_composition_mut().expect("comp");
            let fps = comp.frame_rate;
            let dur = comp.duration;
            let layer = project::Layer::shape(
                "path_fill_e2e",
                "P",
                project::ShapeType::Path {
                    path_data: "M 20 20 L 220 20 L 220 120 L 20 120 Z".to_string(),
                    fill: project::Property::new("Fill", project::Color::TRANSPARENT),
                    fill_gradient: None,
                    stroke: project::Property::new("Stroke", project::Color::TRANSPARENT),
                    stroke_width: project::Property::new("Stroke Width", 0.0),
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
            s.select_layer(Some("path_fill_e2e".to_string()));
            cx.notify();
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find("path_fill_swatch").visible(),
            "path Fill row must render"
        );
    })
    .expect("update_window failed");
    // Fill red through the shared setter; the closed path must hold ink.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.set_layer_shape_fill("path_fill_e2e", project::Color::rgb(1.0, 0.0, 0.0))
                .expect("fill");
            cx.notify();
        });
    });
    let ink = app_view.read_with(cx, |view, cx| {
        use std::collections::HashMap;
        let state = view.state().read(cx);
        let eval = state.evaluate_current_frame().expect("eval");
        let layer = eval
            .get_layer("path_fill_e2e")
            .expect("evaluated path")
            .clone();
        let assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
        let (base_w, base_h) =
            crate::raster::layer::layer_base_dims(&layer, 1920.0, 1080.0, &assets);
        let (buf, _avg, empty) =
            crate::raster::rasterize_layer(crate::raster::RasterizeLayerArgs {
                layer: &layer,
                base_w: base_w,
                base_h: base_h,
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
        assert!(!empty, "filled path must hold ink");
        buf.px.iter().filter(|p| p.r > 0.5 && p.a > 0.5).count()
    });
    assert!(ink > 500, "red path fill must rasterize, got {ink}");
}

#[gpui_kit::test]
fn test_width_profile_section_adds_and_drags_points(cx: &mut TestAppContext) {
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
    let rid = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            let rid = s
                .add_rectangle_shape_layer(200.0, 100.0, None)
                .expect("rect");
            s.select_layer(Some(rid.clone()));
            cx.notify();
            rid
        })
    });
    let plot = SharedString::from(format!("curve_plot_stroke_profile_{rid}"));
    let pt0 = SharedString::from(format!("curve_pt_stroke_profile_{rid}_0"));
    let readout = SharedString::from(format!("curve_readout_stroke_profile_{rid}"));
    // Section starts collapsed: expand it, plot renders empty.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        for _ in 0..12 {
            window.scroll(
                "properties_inspector",
                gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-400.))),
                cx,
            );
            window.render_frame(cx);
            if window
                .try_find("props_section_shape_profile_section")
                .map(|e| e.visible())
                .unwrap_or(false)
            {
                break;
            }
        }
        window.click("props_section_shape_profile_section", cx);
        window.render_frame(cx);
        assert!(
            window.find(plot.clone()).visible(),
            "profile plot must render"
        );
        assert!(
            window.find(readout.clone()).visible(),
            "readout must render"
        );
    })
    .expect("update_window failed");
    // Click the plot middle: adds a point there and renders its handle.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let b = window.find(plot.clone()).bounds();
        let w = b.size.width / px(1.0);
        window.click_at(plot.clone(), gpui::point(px(w * 0.5), px(70.)), cx);
        window.render_frame(cx);
        assert!(
            window.find(pt0.clone()).visible(),
            "added point must render"
        );
    })
    .expect("update_window failed");
    let n = app_view.read_with(cx, |view, cx| {
        match view
            .state()
            .read(cx)
            .active_composition()
            .unwrap()
            .get_layer(&rid)
            .unwrap()
            .source
            .clone()
        {
            project::LayerSource::Shape {
                shape_type: project::ShapeType::Rectangle { width_profile, .. },
            } => width_profile.len(),
            _ => panic!("expected rectangle"),
        }
    });
    assert_eq!(n, 1);
    // Reset clears back to uniform.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.reset_shape_profile(&rid).expect("reset");
            cx.notify();
        });
    });
    let n = app_view.read_with(cx, |view, cx| {
        match view
            .state()
            .read(cx)
            .active_composition()
            .unwrap()
            .get_layer(&rid)
            .unwrap()
            .source
            .clone()
        {
            project::LayerSource::Shape {
                shape_type: project::ShapeType::Rectangle { width_profile, .. },
            } => width_profile.len(),
            _ => panic!("expected rectangle"),
        }
    });
    assert_eq!(n, 0);
}

/// Every color menu must reach the full picker: the tool-default palettes
/// and effect color rows (including Outer Glow, which used to be missed
/// by the wheel map).
#[gpui_kit::test]
fn test_every_color_menu_has_picker(cx: &mut TestAppContext) {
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

    // Tool settings are shown with no layer selected.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(None);
            s.set_tool(crate::state::EditorTool::Text);
            cx.notify();
        });
    });
    let _ = cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("tool_text_color_picker_btn").is_some(),
            "text color menu needs a custom picker entry"
        );
        window.click("tool_text_color_picker_btn", cx);
        window.render_frame(cx);
        assert!(
            window.try_find("tool_text_color_tab_rgb").is_some(),
            "the full RGB/HEX/HSV editor must open"
        );
    });

    // Effect color rows likewise expose their wheel editor.
    let eff_id = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _cx| {
            let lid = s
                .add_solid_layer("Picker Solid", project::Color::WHITE, 0, 0)
                .expect("solid layer");
            s.select_layer(Some(lid));
            s.add_effect_to_selected_layer(project::EffectType::outer_glow(
                20.0,
                50.0,
                100.0,
                project::Color::BLUE,
                50.0,
            ))
            .expect("outer glow")
        })
    });
    let _ = cx.update_window(handle.into(), |_, window, cx| {
        for _ in 0..8 {
            window.render_frame(cx);
            if window
                .try_find(SharedString::from(format!("fx_wheel_btn_color_{eff_id}")))
                .map(|e| e.visible())
                .unwrap_or(false)
            {
                break;
            }
            window.scroll(
                "properties_inspector",
                gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-300.))),
                cx,
            );
        }
        window.render_frame(cx);
        let btn = format!("fx_wheel_btn_color_{eff_id}");
        assert!(
            window
                .try_find(SharedString::from(btn.clone()))
                .map(|e| e.visible())
                .unwrap_or(false),
            "Outer Glow color row needs a visible Edit/picker button"
        );
        window.click(SharedString::from(btn), cx);
        window.render_frame(cx);
        assert!(
            window
                .try_find(SharedString::from(format!("fx_color_{eff_id}_tab_rgb")))
                .is_some(),
            "Outer Glow picker editor must render on click"
        );
    });
}

#[gpui_kit::test]
fn test_color_hue_click_commits_single_undo_step(cx: &mut TestAppContext) {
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
            // Opaque red stroke so the hue drag has something to change.
            s.set_layer_shape_stroke(&rid, project::Color::rgb(1.0, 0.0, 0.0))
                .expect("stroke");
            s.set_layer_shape_stroke_width(&rid, 4.0).expect("width");
            cx.notify();
        });
    });
    // Open the stroke editor, then click the hue bar midpoint (cyan).
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("shape_stroke_wheel", cx);
        window.render_frame(cx);
        let bar = SharedString::from("shape_stroke_hue_bar");
        let b = window.find(bar.clone()).bounds();
        let w = b.size.width / px(1.0);
        window.click_at(bar, gpui::point(px(w * 0.5), px(10.)), cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    let hue_of = |app_view: &Entity<AppView>, cx: &mut TestAppContext| {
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
                    shape_type: project::ShapeType::Rectangle { stroke, .. },
                } => {
                    let (h, _, _) = crate::color_editor::rgb_to_hsv(
                        stroke.value.r,
                        stroke.value.g,
                        stroke.value.b,
                    );
                    h
                }
                _ => panic!("expected rectangle"),
            }
        })
    };
    let hue = hue_of(&app_view, cx);
    assert!(
        (hue - 180.0).abs() < 30.0,
        "hue bar midpoint must shift red toward cyan, got {hue}"
    );
    // One undo step reverts the whole gesture (press checkpoint only).
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            assert!(s.undo());
            cx.notify();
        });
    });
    let hue = hue_of(&app_view, cx);
    assert!(
        hue < 30.0 || hue > 330.0,
        "undo must restore red, got {hue}"
    );
}

#[gpui_kit::test]
fn test_kit_components_drive_commands(cx: &mut TestAppContext) {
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
    // Keyboard action selects the Pen tool (same command as clicking).
    cx.update_window(handle.into(), |_, window, cx| {
        let focus_handle = app_view.read(cx).focus_handle().clone();
        window.focus(&focus_handle, cx);
        window.render_frame(cx);
        window.press("g", cx);
    })
    .expect("update_window failed");
    assert_eq!(
        app_view.read_with(cx, |view, cx| view.state().read(cx).active_tool),
        crate::state::EditorTool::Pen
    );
    // Top-bar Text button selects Text.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("top_tool_btn_text").visible());
        window.click("top_tool_btn_text", cx);
    })
    .expect("update_window failed");
    assert_eq!(
        app_view.read_with(cx, |view, cx| view.state().read(cx).active_tool),
        crate::state::EditorTool::Text
    );
    // Kit Checkbox toggles the boolean param.
    let noise = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            s.select_layer(Some("layer_accent".to_string()));
            s.add_effect_to_selected_layer(project::EffectType::noise_generator(50.0, false))
                .unwrap()
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Cards start expanded: scroll into view to reach rows.
        let disc = SharedString::from(format!("effect_disclosure_{noise}"));
        for _ in 0..8 {
            window.scroll(
                "properties_inspector",
                gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-400.))),
                cx,
            );
            window.render_frame(cx);
            if window
                .try_find(disc.clone())
                .map(|e| e.visible())
                .unwrap_or(false)
            {
                break;
            }
        }
        // Cards start expanded: no toggle needed before clicking rows.
        let id = SharedString::from(format!("fx_bool_monochrome_{noise}"));
        assert!(window.find(id.clone()).visible());
        window.click(id, cx);
    })
    .expect("update_window failed");
    assert!(app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let comp = s.active_composition().unwrap();
        let layer = comp.get_layer("layer_accent").unwrap();
        let eff = layer.get_effect(&noise).unwrap();
        matches!(
            &eff.effect_type,
            project::EffectType::NoiseGenerator { monochrome, .. } if monochrome.value
        )
    }));
}

#[gpui_kit::test]
fn test_balance_range_picker_filters_sliders(cx: &mut TestAppContext) {
    // Color Balance range picker: Shadows shows only shadow sliders,
    // switching to Midtones swaps the visible rows.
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
    let bal = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            s.select_layer(Some("layer_accent".to_string()));
            s.add_effect_to_selected_layer(project::EffectType::Stock {
                plugin: project::StockPlugin::ColorBalance,
                params: project::EffectType::stock_params(project::StockPlugin::ColorBalance),
                colors: project::EffectType::stock_colors(project::StockPlugin::ColorBalance),
            })
            .unwrap()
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
    let cat = SharedString::from(format!("stock_balance_cat_{bal}"));
    let shadow_row = SharedString::from(format!("param_shadows_cyan_red_{bal}"));
    let mid_row = SharedString::from(format!("param_midtones_cyan_red_{bal}"));
    let hi_row = SharedString::from(format!("param_highlights_cyan_red_{bal}"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Cards start expanded.
        window.render_frame(cx);
        assert!(window.find(cat.clone()).visible());
        // Default range: Shadows only.
        assert!(window.find(shadow_row.clone()).visible());
        assert!(window.try_find(mid_row.clone()).is_none());
        assert!(window.try_find(hi_row.clone()).is_none());
        // Switch to Midtones.
        window.click(cat.clone(), cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(mid_row.clone()).visible());
        assert!(window.try_find(shadow_row.clone()).is_none());
        assert!(window.try_find(hi_row.clone()).is_none());
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn test_color_editor_layout_no_presets_and_commits(cx: &mut TestAppContext) {
    // Reference-styled editor: tabs, SV field, sliders, numeric
    // fields, hex, NEW/ORIG render; no preset swatches anywhere.
    // Bar click commits to the model; ORIG reverts.
    use gpui_kit::test::TestWindowExt;
    use project::LayerSource;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1440.), px(1600.)), |window, cx| {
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
        // Reference layout elements are all present (RGB tab default).
        for id in [
            "solid_color_tab_rgb",
            "solid_color_tab_hex",
            "solid_color_tab_hsv",
            "solid_color_sv_field",
            "solid_color_hue_bar",
            "solid_color_alpha_bar",
            "solid_color_num_r",
            "solid_color_num_g",
            "solid_color_num_b",
            "solid_color_orig_swatch",
        ] {
            assert!(window.find(id).visible(), "{id}");
        }
        // HEX tab swaps the numeric section for the hex field.
        window.click("solid_color_tab_hex", cx);
    })
    .expect("update_window failed");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("solid_color_hex_input").visible());
        assert!(window.try_find("solid_color_num_r").is_none());
        // Back to RGB for the commit checks below.
        window.click("solid_color_tab_rgb", cx);
        window.render_frame(cx);
        // No preset swatches in the selector.
        assert!(window.try_find("solid_color_palette_#FFFFFF").is_none());
    })
    .expect("update_window failed");
    let solid_of = |app_view: &Entity<AppView>, cx: &mut TestAppContext| {
        app_view.read_with(cx, |view, cx| {
            let layer = view
                .state()
                .read(cx)
                .active_composition()
                .unwrap()
                .get_layer("layer_bg")
                .unwrap()
                .clone();
            match layer.source {
                LayerSource::Solid { color, .. } => color.value,
                _ => panic!("layer_bg must be solid"),
            }
        })
    };
    let before = solid_of(&app_view, cx);
    // Click the R bar near full: red channel commits live.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let b = window.find("solid_color_r_bar").bounds();
        let w = b.size.width / px(1.0);
        window.click_at("solid_color_r_bar", gpui::point(px(w - 1.0), px(10.0)), cx);
    })
    .expect("update_window failed");
    let picked = solid_of(&app_view, cx);
    assert!(
        picked.r > 0.95,
        "R bar click must drive red, got {picked:?}"
    );
    // ORIG reverts to the snapshot taken when the section opened.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("solid_color_orig_swatch", cx);
    })
    .expect("update_window failed");
    let reverted = solid_of(&app_view, cx);
    assert!(
        (reverted.r - before.r).abs() < 0.01
            && (reverted.g - before.g).abs() < 0.01
            && (reverted.b - before.b).abs() < 0.01,
        "ORIG must revert, was {before:?} got {reverted:?}"
    );
}

#[gpui_kit::test]
fn test_ae_chrome_visible(cx: &mut TestAppContext) {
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
            cx.notify();
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // AE top bar (single tool home: shape group + quick-add).
        assert!(window.find("active_tool_pill").visible());
        assert!(window.find("snapping_toggle").visible());
        assert!(window.find("toggle_timeline_full_width_button").visible());
        // Top-bar tool group + quick-add, transport.
        assert!(window.find("top_tool_btn_shape").visible());
        assert!(window.find("quick_add_center_button").visible());
        assert!(window.find("timecode_display").visible());
        assert!(window.find("transport_play").visible());
    })
    .expect("update_window failed");
    // Snapping toggle persists through state (toolbar wiring).
    assert!(app_view.read_with(cx, |view, cx| view.state().read(cx).snapping));
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.toggle_snapping();
            cx.notify();
        });
    });
    assert!(!app_view.read_with(cx, |view, cx| view.state().read(cx).snapping));
}

#[gpui_kit::test]
fn test_pen_curve_overlay_visible(cx: &mut TestAppContext) {
    use project::Vec2;
    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(1000.)), |window, cx| {
        window.activate_window();
        window.set_window_title("Motion Compositor");
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    // Draw a two-point pen path (selects the new path layer).
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            let _ = s.pen_press_at(Vec2::new(-100.0, -50.0), None);
            cx.notify();
        });
    });
    app_view.update(cx, |view, cx| {
        let sel = view.state().read(cx).selected_layer_id.clone().unwrap();
        view.state().update(cx, |s, cx| {
            let _ = s.pen_press_at(Vec2::new(100.0, 60.0), Some(sel));
            cx.notify();
        });
    });
    cx.run_until_parked();
    // The spline overlay must be painted for the selected path layer.
    let visible = cx
        .update_window(handle.into(), |_, window, _| {
            window.try_find("pen_curve_overlay").map(|e| e.visible())
        })
        .expect("window update");
    assert_eq!(visible, Some(true));
}

#[test]
fn test_parented_pen_path_stays_rendered() {
    use crate::state::EditorState;
    use project::Vec2;

    let mut state = EditorState::new();
    // Pen path in arbitrary comp coords (negative + off-origin).
    let pid = state.pen_press_at(Vec2::new(-100.0, -50.0), None).unwrap();
    let sel = state.selected_layer_id.clone().unwrap();
    state
        .pen_press_at(Vec2::new(100.0, 60.0), Some(sel))
        .unwrap();
    // Parent to the background: layer inherits parent's transform and stays in the render list
    assert!(state.set_layer_parent(&pid, Some("layer_bg".to_string())));
    let parent_world = state.layer_world_matrix_fast("layer_bg").unwrap();
    let child_world = state.layer_world_matrix_fast(&pid).unwrap();
    let (anchor, pos, scale, rot) = state
        .active_composition()
        .unwrap()
        .get_layer(&pid)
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
    let eval = state.evaluate_current_frame().unwrap();
    let layer = eval.get_layer(&pid).expect("parented pen layer evaluated");
    assert!(
        eval.render_list.contains(&pid),
        "parented layer must stay rendered"
    );
    let (origin, size) = project::Path::from_svg(match &layer.source {
        project::LayerSource::Shape {
            shape_type: project::ShapeType::Path { path_data, .. },
        } => path_data,
        _ => panic!("pen layer must be a path shape"),
    })
    .frame(8.0)
    .unwrap();
    let bbox =
        layer.local_to_world_bbox(&compositor::BoundingBox2D::from_origin_size(origin, size));
    assert!(bbox.width() > 200.0 && bbox.height() > 100.0, "{bbox:?}");
}

#[test]
fn test_pen_press_routing() {
    use crate::state::EditorState;
    use project::{LayerSource, ShapeType, Vec2};

    let mut state = EditorState::new();
    // Empty pick creates a fresh path layer.
    let id1 = state
        .pen_press_at(Vec2::new(10.0, 10.0), None)
        .expect("create");
    // Picking the new path layer appends instead of creating.
    let id2 = state
        .pen_press_at(Vec2::new(20.0, 20.0), Some(id1.clone()))
        .expect("append");
    assert_eq!(id1, id2);
    let count = match &state
        .active_composition()
        .unwrap()
        .get_layer(&id1)
        .unwrap()
        .source
    {
        LayerSource::Shape {
            shape_type: ShapeType::Path { path_data, .. },
        } => project::Path::from_svg(path_data).points.len(),
        _ => 0,
    };
    assert_eq!(count, 2);
    // Picking a text layer selects it and draws its baseline.
    let tid = state.add_text_layer("Hi", None).expect("text");
    let picked = state
        .pen_press_at(Vec2::new(5.0, 5.0), Some(tid.clone()))
        .expect("text pen");
    assert_eq!(picked, tid);
    assert_eq!(state.selected_layer_id.as_deref(), Some(tid.as_str()));
    // Text tool press selects existing text, creates on empty space.
    let same = state
        .text_press_at(Vec2::ZERO, Some(tid.clone()))
        .expect("select text");
    assert_eq!(same, tid);
    let fresh = state
        .text_press_at(Vec2::new(300.0, 300.0), None)
        .expect("new text");
    assert_ne!(fresh, tid);
}

#[gpui_kit::test]
fn test_project_composition_menu_open_delete(cx: &mut TestAppContext) {
    // Project composition menu: Open switches, Delete removes.
    use crate::panels::ProjectContextMenuTarget;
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
    let n0 = app_view.read_with(cx, |view, cx| {
        view.state().read(cx).project.compositions.len()
    });
    let comp2 = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            s.create_composition("Comp 2", 1920, 1080, 30.0, 5.0)
        })
    });
    let open_comp_menu =
        |app_view: &gpui_kit::Entity<AppView>, cx: &mut TestAppContext, cid: &str| {
            let cid = cid.to_string();
            app_view.update(cx, |view, cx| {
                view.panels().project.update(cx, |p, _| {
                    p.open_context_menu(
                        ProjectContextMenuTarget::Composition(cid),
                        gpui::point(gpui::px(50.), gpui::px(50.)),
                    );
                });
            });
        };
    open_comp_menu(&app_view, cx, "comp_main");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("proj_ctx_open_comp").visible());
        assert!(window.find("proj_ctx_del_comp").visible());
        window.click("proj_ctx_open_comp", cx);
    })
    .expect("update_window failed");
    assert!(app_view.read_with(cx, |view, cx| {
        view.state().read(cx).active_comp_id == "comp_main"
    }));

    open_comp_menu(&app_view, cx, &comp2);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("proj_ctx_del_comp", cx);
    })
    .expect("update_window failed");
    assert!(app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        s.project.compositions.len() == n0 && s.active_comp_id == "comp_main"
    }));
}
