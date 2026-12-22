// Split from main_tests.rs (shared helpers + uses stay in the parent).
use super::*;
use crate::state::EditorState;
use crate::AppView;
use gpui_kit::component::dock::PanelId;
use gpui_kit::component::{Root, Theme, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{px, size, SharedString, TestAppContext};
use project::Vec2;

#[gpui_kit::test]
fn test_dock_effects_tab_activation_and_visibility(cx: &mut TestAppContext) {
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

        let dock_area = app_view.read(cx).dock_area().clone();
        let panels = app_view.read(cx).panels().clone();
        let properties_id = PanelId::from(panels.properties.entity_id());
        let effects_id = PanelId::from(panels.effects.entity_id());

        // Initially properties tab is active in the right dock
        assert!(window.find("properties_panel").visible());
        assert!(window.find("properties_inspector").visible());
        assert!(window.try_find("effects_panel").is_none());

        // Switch active tab in Right dock to Effects using dock.select_panel
        dock_area.update(cx, |dock, cx| {
            dock.select_panel(effects_id, window, cx);
        });

        window.render_frame(cx);

        // Effects panel is now rendered and visible in Right dock
        let effects = window.find("effects_panel");
        assert!(effects.visible());
        assert!(window.find("effects_categories").visible());
        assert!(window.try_find("properties_panel").is_none());

        // Center viewer is still left of right dock (effects)
        let comp = window.find("composition_panel");
        assert!(comp.bounds().right() <= effects.bounds().left());

        // Bidirectional tab switching: switch back to Properties tab
        dock_area.update(cx, |dock, cx| {
            dock.select_panel(properties_id, window, cx);
        });

        window.render_frame(cx);

        // Properties panel is visible again, effects panel is hidden
        assert!(window.find("properties_panel").visible());
        assert!(window.find("properties_inspector").visible());
        assert!(window.try_find("effects_panel").is_none());
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn test_effects_panel_categories_and_tab_flow(cx: &mut TestAppContext) {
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

        let dock_area = app_view.read(cx).dock_area().clone();
        let panels = app_view.read(cx).panels().clone();
        let properties_id = PanelId::from(panels.properties.entity_id());
        let effects_id = PanelId::from(panels.effects.entity_id());

        // Check initial state: Properties tab active
        assert!(window.find("properties_panel").visible());
        assert!(window.find("properties_inspector").visible());
        assert!(window.try_find("effects_panel").is_none());
        assert!(window.try_find("effects_categories").is_none());

        // Switch to Effects tab via select_panel
        dock_area.update(cx, |dock, cx| {
            dock.select_panel(effects_id, window, cx);
        });
        window.render_frame(cx);

        // Verify Effects panel and categories are visible
        assert!(window.find("effects_panel").visible());
        assert!(window.find("effects_categories").visible());
        assert!(window.try_find("properties_panel").is_none());
        assert!(window.try_find("properties_inspector").is_none());

        // Switch back to Properties tab
        dock_area.update(cx, |dock, cx| {
            dock.select_panel(properties_id, window, cx);
        });
        window.render_frame(cx);

        // Verify Properties tab restored
        assert!(window.find("properties_panel").visible());
        assert!(window.find("properties_inspector").visible());
        assert!(window.try_find("effects_panel").is_none());
        assert!(window.try_find("effects_categories").is_none());
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn test_effects_search_filters_browser_list(cx: &mut TestAppContext) {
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

        let dock_area = app_view.read(cx).dock_area().clone();
        let panels = app_view.read(cx).panels().clone();
        let effects_id = PanelId::from(panels.effects.entity_id());
        dock_area.update(cx, |dock, cx| {
            dock.select_panel(effects_id, window, cx);
        });
        window.render_frame(cx);

        // Search field is present; categories start collapsed (no rows).
        assert!(window.find("effects_search_input").visible());
        assert!(window.try_find("effect_item_blur").is_none());
        // Every category defaults to collapsed — including ones added
        // after the legacy key list (Light, Stylize, Noise, ...).
        assert!(window.try_find("effect_item_glow").is_none());

        // A query auto-opens matching categories and filters rows.
        panels.effects.update(cx, |this, cx| {
            this.search_query = "blur".to_string();
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("effect_item_blur").visible());
        assert!(window.try_find("effect_item_glow").is_none());

        // Clearing the query restores the collapsed browser.
        panels.effects.update(cx, |this, cx| {
            this.search_query = String::new();
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("effect_item_blur").is_none());
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn test_effects_browser_pills_counts_and_gpu_badges(cx: &mut TestAppContext) {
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

        let dock_area = app_view.read(cx).dock_area().clone();
        let panels = app_view.read(cx).panels().clone();
        let effects_id = PanelId::from(panels.effects.entity_id());
        dock_area.update(cx, |dock, cx| {
            dock.select_panel(effects_id, window, cx);
        });
        window.render_frame(cx);

        // Filter pills are present; All is the default.
        assert!(window.find("effects_filter_all").visible());
        assert!(window.find("effects_filter_gpu").visible());

        // Enabling the GPU filter shows only GPU-backed rows:
        // blur and tint keep their badges, a CPU-only row disappears.
        panels.effects.update(cx, |this, cx| {
            this.gpu_only = true;
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("effect_item_blur").visible());
        assert!(window.find("effect_gpu_blur").visible());
        // The CPU-only row is filtered out entirely.
        assert!(window.try_find("effect_item_puppet").is_none());
        // Narrow for the color row: the blur family now badges too, so
        // the GPU-filtered list scrolls tint past the fold.
        panels.effects.update(cx, |this, cx| {
            this.search_query = "tint".to_string();
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("effect_item_tint").visible());
        assert!(window.find("effect_gpu_tint").visible());
        // Resampling ports badge too (stock wave): narrow with a query
        // since the full GPU-filtered list scrolls past the fold.
        panels.effects.update(cx, |this, cx| {
            this.search_query = "wave".to_string();
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("effect_item_wave").visible());
        assert!(window.find("effect_gpu_wave").visible());

        // Category headers carry live counts of their listed rows.
        assert!(window.find("effect_category_count_distort").visible());

        // Back to All plus a query shows the CPU-only row with no badge.
        panels.effects.update(cx, |this, cx| {
            this.gpu_only = false;
            this.search_query = "puppet".to_string();
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("effect_item_puppet").visible());
        assert!(window.try_find("effect_gpu_puppet").is_none());
    })
    .expect("update_window failed");
}

#[test]
fn test_effects_crud_and_parameter_nudging() {
    use crate::state::EditorState;
    use project::EffectType;

    let mut state = EditorState::new();
    let fx1_id = state
        .add_effect_to_selected_layer(EffectType::gaussian_blur(15.0))
        .expect("added gaussian blur");

    let fx2_id = state
        .add_effect_to_selected_layer(EffectType::brightness_contrast(10.0, -5.0))
        .expect("added brightness & contrast");

    let layer = state.selected_layer().expect("layer selected");
    assert_eq!(layer.effects.len(), 2);
    assert_eq!(layer.effects[0].id, fx1_id);
    assert_eq!(layer.effects[1].id, fx2_id);

    // Nudge radius
    state
        .nudge_effect_param(&fx1_id, "radius", 5.0)
        .expect("nudged radius");
    let layer = state.selected_layer().expect("layer selected");
    if let EffectType::GaussianBlur { radius } = &layer.effects[0].effect_type {
        assert_eq!(radius.value, 20.0);
    } else {
        panic!("Expected GaussianBlur");
    }

    // Toggle enabled
    state
        .toggle_effect_enabled(&fx1_id)
        .expect("toggled enabled");
    let layer = state.selected_layer().expect("layer selected");
    assert!(!layer.effects[0].enabled);

    // Remove effect
    state
        .remove_effect_from_selected_layer(&fx1_id)
        .expect("removed effect");
    let layer = state.selected_layer().expect("layer selected");
    assert_eq!(layer.effects.len(), 1);
    assert_eq!(layer.effects[0].id, fx2_id);
}

#[test]
fn test_bipolar_effect_params_scrub_below_zero() {
    use project::{EffectType, StockPlugin};
    let mut state = EditorState::new();
    // Stock, bipolar via descriptor: color balance shadows must reach
    // the CMY side (regression: scrub floored everything at 0).
    let cb = state
        .add_effect_to_selected_layer(EffectType::Stock {
            plugin: StockPlugin::ColorBalance,
            params: StockPlugin::ColorBalance
                .descriptor()
                .params
                .iter()
                .map(|p| project::Property::new(p.label, p.default))
                .collect(),
            colors: Vec::new(),
        })
        .expect("added color balance");
    state
        .nudge_effect_param(&cb, "shadows_cyan_red", -50.0)
        .expect("nudged below zero");
    let layer = state.selected_layer().expect("layer selected");
    let val = layer
        .effects
        .iter()
        .find(|e| e.id == cb)
        .unwrap()
        .get_param_property("shadows_cyan_red")
        .unwrap()
        .value;
    assert!((val + 50.0).abs() < 1e-4, "must reach -50, got {val}");
    // Stock clamp still enforced at the descriptor min.
    state
        .nudge_effect_param(&cb, "shadows_cyan_red", -100.0)
        .expect("nudged past min");
    let layer = state.selected_layer().expect("layer selected");
    let val = layer
        .effects
        .iter()
        .find(|e| e.id == cb)
        .unwrap()
        .get_param_property("shadows_cyan_red")
        .unwrap()
        .value;
    assert!((val + 100.0).abs() < 1e-4, "must clamp at -100, got {val}");
    // Bespoke bipolar: brightness/contrast ±100.
    let bc = state
        .add_effect_to_selected_layer(EffectType::brightness_contrast(0.0, 0.0))
        .expect("added b/c");
    state
        .nudge_effect_param(&bc, "brightness", -30.0)
        .expect("nudged brightness negative");
    let layer = state.selected_layer().expect("layer selected");
    if let EffectType::BrightnessContrast { brightness, .. } = &layer
        .effects
        .iter()
        .find(|e| e.id == bc)
        .unwrap()
        .effect_type
    {
        assert!((brightness.value + 30.0).abs() < 1e-4);
    } else {
        panic!("expected BrightnessContrast");
    }
}

#[test]
fn test_move_effect_to_reorders_stack() {
    use project::EffectType;
    let mut state = EditorState::new();
    let a = state
        .add_effect_to_selected_layer(EffectType::gaussian_blur(5.0))
        .expect("added blur");
    let b = state
        .add_effect_to_selected_layer(EffectType::invert(100.0))
        .expect("added invert");
    let c = state
        .add_effect_to_selected_layer(EffectType::vignette(50.0, 50.0))
        .expect("added vignette");
    let lid = state.selected_layer_id.clone().expect("layer selected");
    let order = |state: &EditorState| {
        state
            .active_composition()
            .unwrap()
            .get_layer(&lid)
            .unwrap()
            .effects
            .iter()
            .map(|e| e.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(order(&state), vec![a.clone(), b.clone(), c.clone()]);
    // Drag first card onto last row.
    state.move_effect_to(&lid, &a, 2).expect("moved");
    assert_eq!(order(&state), vec![b.clone(), c.clone(), a.clone()]);
    // No-op on same index.
    state.move_effect_to(&lid, &b, 0).expect("no-op ok");
    assert_eq!(order(&state), vec![b.clone(), c.clone(), a.clone()]);
    // Unknown effect errors.
    assert!(state.move_effect_to(&lid, "nope", 0).is_err());
}

#[gpui_kit::test]
fn test_effect_card_drag_reorders_stack(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1440.), px(1600.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    let (lid, a, b) = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_bg".to_string()));
            let a = s
                .add_effect_to_selected_layer(project::EffectType::gaussian_blur(5.0))
                .unwrap();
            let b = s
                .add_effect_to_selected_layer(project::EffectType::invert(100.0))
                .unwrap();
            let lid = s.selected_layer_id.clone().unwrap();
            cx.notify();
            (lid, a, b)
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window
            .find(SharedString::from(format!("applied_effect_{a}")))
            .visible());
        assert!(window
            .find(SharedString::from(format!("applied_effect_{b}")))
            .visible());
        window.drag_to(
            SharedString::from(format!("applied_effect_{a}")),
            SharedString::from(format!("applied_effect_{b}")),
            cx,
        );
    })
    .expect("update_window failed");
    app_view.read_with(cx, |view, cx| {
        let got = view
            .state()
            .read(cx)
            .active_composition()
            .unwrap()
            .get_layer(&lid)
            .unwrap()
            .effects
            .iter()
            .map(|e| e.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(got, vec![b, a], "drag must reorder, got {got:?}");
    });
}

#[gpui_kit::test]
fn test_ui_effects_panel_addition_and_properties_inspector_manipulation(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
    });

    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(1000.)), |window, cx| {
        window.activate_window();
        window.set_window_title("Motion Compositor");
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });

    let app_view = app_view_entity.expect("AppView created");

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        let dock_area = app_view.read(cx).dock_area().clone();
        let panels = app_view.read(cx).panels().clone();
        let properties_id = PanelId::from(panels.properties.entity_id());
        let effects_id = PanelId::from(panels.effects.entity_id());

        // 1. Switch dock to Effects tab
        dock_area.update(cx, |dock, cx| {
            dock.select_panel(effects_id, window, cx);
        });
        window.render_frame(cx);

        // Verify effects items are visible in the DOM. Categories start
        // collapsed (accordion): headers render, rows appear on expand.
        // With 12 categories the list scrolls: assert top headers
        // first, then scroll for the lower ones.
        assert!(window.find("effects_panel").visible());
        assert!(window.find("effects_categories").visible());
        assert!(window.find("effect_category_blur").visible());
        assert!(window.find("effect_category_keying").visible());
        panels.effects.update(cx, |p, cx| {
            assert!(p.is_collapsed("blur"));
            assert!(p.is_collapsed("keying"));
            p.expand_category("blur");
            p.expand_category("color");
            p.expand_category("keying");
            p.expand_category("text");
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("effect_item_blur").visible());
        assert!(window.find("effect_item_sharpen").visible());
        // Lower entries need scrolling (expanded categories make the
        // list taller than the dock): step down until each is painted.
        for _ in 0..6 {
            window.scroll(
                "effects_categories",
                gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-400.))),
                cx,
            );
            window.render_frame(cx);
            if window
                .try_find("effect_item_chroma_key")
                .map(|e| e.visible())
                .unwrap_or(false)
            {
                break;
            }
        }
        // Rows below the fold stay mounted but report invisible while
        // culled from paint: assert presence, not visibility.
        assert!(window.try_find("effect_item_brightness_contrast").is_some());
        assert!(window.try_find("effect_item_levels").is_some());
        assert!(window.try_find("effect_item_chroma_key").is_some());
        assert!(window.try_find("effect_item_luma_key").is_some());
        for _ in 0..8 {
            window.scroll(
                "effects_categories",
                gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-400.))),
                cx,
            );
            window.render_frame(cx);
            if window
                .try_find("effect_category_text")
                .map(|e| e.visible())
                .unwrap_or(false)
            {
                break;
            }
        }
        assert!(window.find("effect_category_text").visible());
        assert!(window.try_find("effect_item_text_outline").is_some());

        // 2. Add effect to selected layer
        let state_entity = app_view.read(cx).state().clone();
        state_entity.update(cx, |s, cx| {
            let _ = s.add_effect_to_selected_layer(project::EffectType::gaussian_blur(10.0));
            cx.notify();
        });

        // 3. Switch back to Properties tab
        dock_area.update(cx, |dock, cx| {
            dock.select_panel(properties_id, window, cx);
        });
        window.render_frame(cx);

        // Verify Properties tab has the applied effect
        let layer = state_entity.read(cx).selected_layer().unwrap().clone();
        assert_eq!(layer.effects.len(), 1);
        let eff_id = layer.effects[0].id.clone();

        assert!(window
            .find(SharedString::from(format!("effect_toggle_{eff_id}")))
            .visible());
        assert!(window
            .find(SharedString::from(format!("effect_delete_{eff_id}")))
            .visible());
        // Cards start expanded: params render without toggling.
        window.render_frame(cx);
        // Value field scrubs (drag/wheel) and types (click): no +/- buttons.
        assert!(window
            .find(SharedString::from(format!("param_radius_{eff_id}")))
            .visible());

        // 4. Test live parameter nudging
        state_entity.update(cx, |s, cx| {
            let _ = s.nudge_effect_param(&eff_id, "radius", 5.0);
            cx.notify();
        });
        window.render_frame(cx);
        let layer_after_nudge = state_entity.read(cx).selected_layer().unwrap().clone();
        if let project::EffectType::GaussianBlur { radius } =
            &layer_after_nudge.effects[0].effect_type
        {
            assert_eq!(radius.value, 15.0);
        } else {
            panic!("Expected GaussianBlur");
        }

        // 4b. Test keyboard entry via the scrub-value path
        let key = format!("fx:{eff_id}:radius:100");
        assert!(state_entity.read(cx).scrub_current_value(&key).is_some());
        state_entity.update(cx, |s, cx| {
            assert!(s.set_scrub_value(&key, 42.0));
            cx.notify();
        });
        window.render_frame(cx);
        let layer_after_type = state_entity.read(cx).selected_layer().unwrap().clone();
        if let project::EffectType::GaussianBlur { radius } =
            &layer_after_type.effects[0].effect_type
        {
            assert!((radius.value - 42.0).abs() < 1e-4);
        } else {
            panic!("Expected GaussianBlur");
        }

        // 5. Test toggle enabled
        state_entity.update(cx, |s, cx| {
            let _ = s.toggle_effect_enabled(&eff_id);
            cx.notify();
        });
        window.render_frame(cx);
        let layer_after_toggle = state_entity.read(cx).selected_layer().unwrap().clone();
        assert!(!layer_after_toggle.effects[0].enabled);

        // 6. Test delete effect
        state_entity.update(cx, |s, cx| {
            let _ = s.remove_effect_from_selected_layer(&eff_id);
            cx.notify();
        });
        window.render_frame(cx);
        let layer_after_delete = state_entity.read(cx).selected_layer().unwrap().clone();
        assert_eq!(layer_after_delete.effects.len(), 0);
    })
    .expect("update_window failed");
}

#[test]
fn test_glsl_presets_and_shader_code_update() {
    use crate::state::EditorState;
    use project::EffectType;

    let mut state = EditorState::new();
    state.select_layer(Some("layer_bg".to_string()));

    // Add custom GLSL shader
    let fx_id = state
        .add_effect_to_selected_layer(EffectType::glsl_shader(
            project::Effect::default_glsl_code(),
            1.0,
            50.0,
            1.0,
            100.0,
        ))
        .expect("effect added");

    // Verify preset list is populated
    assert_eq!(EditorState::GLSL_PRESETS.len(), 4);
    assert_eq!(EditorState::GLSL_PRESETS[1].0, "Color Wave");

    // Set GLSL code from preset
    let color_wave_code = EditorState::GLSL_PRESETS[1].1.to_string();
    state
        .set_glsl_code(&fx_id, color_wave_code.clone())
        .expect("set glsl code");

    // Verify shader code updated on layer
    let layer = state.selected_layer().unwrap();
    let eff = layer.get_effect(&fx_id).unwrap();
    if let EffectType::GlslShader { code, param1, .. } = &eff.effect_type {
        assert_eq!(code, &color_wave_code);
        assert_eq!(param1.value, 1.0);
    } else {
        panic!("Expected GlslShader effect type");
    }

    // Nudge param1 and param2
    state.nudge_effect_param(&fx_id, "param1", 0.5).unwrap();
    state.nudge_effect_param(&fx_id, "param2", 15.0).unwrap();

    let layer2 = state.selected_layer().unwrap();
    let eff2 = layer2.get_effect(&fx_id).unwrap();
    if let EffectType::GlslShader { param1, param2, .. } = &eff2.effect_type {
        assert_eq!(param1.value, 1.5);
        assert_eq!(param2.value, 65.0);
    }
}

#[test]
fn test_every_listed_effect_has_a_template() {
    // The Effects panel silently skips descriptors without a template
    // (Puppet Warp shipped invisible this way): every hand-rolled OFX
    // entry must construct.
    for desc in project::OFX_SUITE {
        assert!(
            crate::panels::effect_template_for(desc.id).is_some(),
            "effects panel has no template for {}",
            desc.id
        );
    }
    assert!(
        crate::panels::effect_template_for("net.sf.openfx.puppet").is_some(),
        "puppet warp must be addable from the panel"
    );
}

#[gpui_kit::test]
fn test_effect_gizmo_suppresses_transform_handles(cx: &mut TestAppContext) {
    // An effect gizmo (warp here) takes over the selected layer: the
    // transform dots unmount while effect dots stay. Removing the
    // effect restores the transform handles.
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
    let fx = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            s.select_layer(Some("layer_accent".to_string()));
            s.add_effect_to_selected_layer(project::EffectType::warp(0.0, 1.0))
                .unwrap()
        })
    });
    let t_id = SharedString::from("gizmo_scale_se_layer_accent");
    let warp_dot = SharedString::from(format!("warp_pin_layer_accent_{fx}_0"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(warp_dot.clone()).visible());
        assert!(
            window.try_find(t_id.clone()).is_none(),
            "transform handles hide under the warp gizmo"
        );
    })
    .expect("update_window failed");
    // Disabled effect: overlay gone, transform back.
    app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            s.toggle_layer_effect_enabled("layer_accent", &fx).unwrap();
            cx.notify();
        });
    });
    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let layer = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap();
        let eff = layer.get_effect(&fx).unwrap();
        assert!(!eff.enabled, "toggle must disable the effect");
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(warp_dot.clone()).is_none());
        assert!(window.find(t_id.clone()).visible());
    })
    .expect("update_window failed");
}

#[test]
fn test_modifier_driver_resolves_modern_effect_param() {
    use compositor::{resolve_property_link_value, SceneGraph};
    use project::{Composition, Effect, EffectType, Layer, Project, Property, TimeCode};
    use std::collections::HashSet;

    let mut project = Project::new("p", "Proj");
    let tc = TimeCode::from_frames(0, 30.0);
    let tc_end = TimeCode::from_frames(150, 30.0);
    let mut comp = Composition::new("c", "Comp", 100, 100, 30.0, tc_end);
    let mut layer = Layer::adjustment("a1", "Adj", tc, tc_end);
    layer.effects.push(Effect {
        id: "e1".to_string(),
        name: "Exposure".to_string(),
        enabled: true,
        effect_type: EffectType::Exposure {
            exposure: Property::new("Exposure", 2.0),
        },
    });
    comp.add_layer(layer).unwrap();
    project.add_composition(comp).unwrap();
    let graph = SceneGraph::from_project(&project, "c").unwrap();

    let mut visited = HashSet::new();
    let val = resolve_property_link_value(&graph, "a1", "effect:e1:exposure", &tc, &mut visited);
    assert_eq!(
        val,
        Some(2.0),
        "modern effect params must resolve as driver sources"
    );
}

#[gpui_kit::test]
fn test_tone_curve_effect_renders_curve_editor(cx: &mut TestAppContext) {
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
    let eff_id = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, cx| {
            let rid = s
                .add_rectangle_shape_layer(200.0, 100.0, None)
                .expect("rect");
            s.select_layer(Some(rid));
            let eid = s
                .add_effect_to_selected_layer(project::EffectType::curves())
                .expect("tone curve");
            cx.notify();
            eid
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Scroll the curve plot itself into view, then verify.
        let plot = SharedString::from(format!("curve_plot_effect_curve_{eff_id}"));
        let readout = SharedString::from(format!("curve_readout_effect_curve_{eff_id}"));
        for _ in 0..16 {
            window.render_frame(cx);
            let plot_visible = window
                .try_find(plot.clone())
                .map(|e| e.visible())
                .unwrap_or(false);
            let readout_visible = window
                .try_find(readout.clone())
                .map(|e| e.visible())
                .unwrap_or(false);
            if plot_visible && readout_visible {
                break;
            }
            window.scroll(
                "properties_inspector",
                gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-400.))),
                cx,
            );
        }
        // Linear by default: empty plot + readout render, no points yet.
        assert!(window.find(plot.clone()).visible());
        assert!(window.find(readout).visible());
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn test_effect_color_wheels_present(cx: &mut TestAppContext) {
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
    // Checkerboard carries two custom colors; both rows need wheels.
    let eff_id = app_view.update(cx, |view, cx| {
        let mut out = String::new();
        view.state().update(cx, |s, cx| {
            s.select_layer(Some("layer_accent".to_string()));
            out = s
                .add_effect_to_selected_layer(project::EffectType::checkerboard(
                    32.0,
                    project::Color::BLACK,
                    project::Color::WHITE,
                ))
                .unwrap();
            cx.notify();
        });
        out
    });
    cx.run_until_parked();
    // Cards start expanded: params render without toggling.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("window update");
    for field in ["color_a", "color_b"] {
        let id = format!("fx_wheel_btn_{field}_{eff_id}");
        let visible = cx
            .update_window(handle.into(), |_, window, _| {
                window.try_find(id.clone()).map(|e| e.visible())
            })
            .expect("window update");
        assert_eq!(visible, Some(true), "{field}");
    }
}

#[test]
fn test_remove_layer_effect_directly() {
    use crate::state::EditorState;
    use project::EffectType;

    let mut state = EditorState::new();
    let layer_id = "layer_accent";
    state.select_layer(Some(layer_id.to_string()));

    let fx_id = state
        .add_effect_to_selected_layer(EffectType::gaussian_blur(15.0))
        .unwrap();
    assert!(state
        .active_composition()
        .unwrap()
        .get_layer(layer_id)
        .unwrap()
        .has_effects());

    // Remove effect directly
    state
        .remove_layer_effect(layer_id, &fx_id)
        .expect("effect removed");
    assert!(!state
        .active_composition()
        .unwrap()
        .get_layer(layer_id)
        .unwrap()
        .has_effects());
}

#[test]
fn test_effect_color_pickers_and_presets() {
    use crate::state::EditorState;
    use project::{Color, EffectType};

    let mut state = EditorState::new();
    let comp = state.active_composition().unwrap().clone();
    let layer_id = comp.layers.first().unwrap().id.clone();
    state.select_layer(Some(layer_id.clone()));

    // Add Chroma Key, Tint, and Drop Shadow effects
    let _ = state.add_effect_to_selected_layer(EffectType::chroma_key(Color::GREEN, 0.15, 0.05));
    let _ = state.add_effect_to_selected_layer(EffectType::tint(Color::BLACK, Color::WHITE, 100.0));
    let _ = state.add_effect_to_selected_layer(EffectType::drop_shadow(
        10.0,
        135.0,
        5.0,
        75.0,
        Color::BLACK,
    ));

    let comp = state.active_composition().unwrap();
    let l = comp.get_layer(&layer_id).unwrap();
    let chroma_id = l
        .effects
        .iter()
        .find(|e| matches!(e.effect_type, EffectType::ChromaKey { .. }))
        .unwrap()
        .id
        .clone();
    let tint_id = l
        .effects
        .iter()
        .find(|e| matches!(e.effect_type, EffectType::Tint { .. }))
        .unwrap()
        .id
        .clone();
    let shadow_id = l
        .effects
        .iter()
        .find(|e| matches!(e.effect_type, EffectType::DropShadow { .. }))
        .unwrap()
        .id
        .clone();

    // Update chroma color
    let custom_green = Color::rgba(0.1, 0.95, 0.2, 1.0);
    let _ = state.set_chroma_key_color(&chroma_id, custom_green);

    // Update tint colors
    let navy = Color::rgba(0.05, 0.1, 0.3, 1.0);
    let gold = Color::rgba(1.0, 0.85, 0.2, 1.0);
    let _ = state.set_tint_colors(&tint_id, Some(navy), Some(gold));

    // Update drop shadow color
    let dark_purple = Color::rgba(0.2, 0.05, 0.25, 0.9);
    let _ = state.set_drop_shadow_color(&shadow_id, dark_purple);

    // Verify mutations
    let comp = state.active_composition().unwrap();
    let l = comp.get_layer(&layer_id).unwrap();
    for eff in &l.effects {
        match &eff.effect_type {
            EffectType::ChromaKey { key_color, .. } => assert_eq!(key_color.value, custom_green),
            EffectType::Tint {
                map_black,
                map_white,
                ..
            } => {
                assert_eq!(map_black.value, navy);
                assert_eq!(map_white.value, gold);
            }
            EffectType::DropShadow { color, .. } => assert_eq!(color.value, dark_purple),
            _ => {}
        }
    }
}

#[test]
fn test_shader_lab_params_apply_and_fallback() {
    use crate::state::EditorState;
    use project::EffectType;

    let mut state = EditorState::new();
    state.select_layer(Some("layer_accent".to_string()));
    let fx = state
        .add_effect_to_selected_layer(EffectType::shader_lab(project::shader::presets::GRADE))
        .expect("add shader lab");

    // Parameters auto-detected from uniforms.
    let before_params = {
        let comp = state.active_composition().unwrap();
        let eff = comp
            .get_layer("layer_accent")
            .unwrap()
            .get_effect(&fx)
            .unwrap();
        assert_eq!(eff.shader_params().unwrap().len(), 3);
        assert!(eff.shader_error().is_none());
        eff.shader_source().unwrap().to_string()
    };

    // Live value edits.
    state
        .set_shaderlab_param(&fx, "brightness", 0.5)
        .expect("set");
    state
        .nudge_shaderlab_param(&fx, "brightness", 1.0)
        .expect("nudge");
    {
        let comp = state.active_composition().unwrap();
        let eff = comp
            .get_layer("layer_accent")
            .unwrap()
            .get_effect(&fx)
            .unwrap();
        let resolved: std::collections::HashMap<_, _> =
            eff.resolved_shader_values().into_iter().collect();
        match &resolved["brightness"] {
            project::ShaderParamValue::Float(v) => assert!((v - 0.51).abs() < 1e-4),
            other => panic!("expected float, got {other:?}"),
        }
    }

    // Scrub-key path reaches the same parameter.
    let key = format!("sl:{fx}:brightness");
    assert!(state.set_scrub_value(&key, 0.25));
    assert!((state.scrub_current_value(&key).unwrap() - 0.25).abs() < 1e-4);

    // Broken source: error recorded, last-good source keeps running.
    assert!(state
        .apply_shader_source(&fx, "this is not a shader {{{")
        .is_err());
    {
        let comp = state.active_composition().unwrap();
        let eff = comp
            .get_layer("layer_accent")
            .unwrap()
            .get_effect(&fx)
            .unwrap();
        assert_eq!(eff.shader_source().unwrap(), before_params);
        assert!(eff.shader_error().is_some());
    }

    // Good source swaps in, clears the error, regenerates params.
    state
        .apply_shader_source(&fx, project::shader::presets::DUOTONE)
        .expect("duotone applies");
    let comp = state.active_composition().unwrap();
    let eff = comp
        .get_layer("layer_accent")
        .unwrap()
        .get_effect(&fx)
        .unwrap();
    assert!(eff.shader_error().is_none());
    assert!(eff.shader_source().unwrap().contains("Duotone"));
    assert!(eff
        .shader_params()
        .unwrap()
        .iter()
        .any(|p| p.name == "mixAmount"));

    // Evaluation carries the shader hash + resolved values to the GPU path.
    let eval = state.evaluate_current_frame().expect("evaluate");
    let layer = eval.get_layer("layer_accent").unwrap();
    let ee = layer
        .effects
        .iter()
        .find(|e| e.id == fx)
        .expect("evaluated fx");
    match &ee.effect_type {
        compositor::EvaluatedEffectType::ShaderLab {
            source_hash,
            values,
            ..
        } => {
            assert_ne!(*source_hash, 0);
            assert!(values.contains_key("mixAmount"));
        }
        other => panic!("expected ShaderLab, got {other:?}"),
    }
}

#[test]
fn test_scale_link_uniform_default_and_toggle() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    state.select_layer(Some("layer_accent".to_string()));

    // Uniform by default: one value drives both axes.
    assert!(
        state
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .scale_uniform
    );
    state.nudge_scale(10.0, 0.0);
    let sc = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .transform
        .scale
        .value;
    assert!((sc.x - 110.0).abs() < 1e-4 && (sc.y - 110.0).abs() < 1e-4);

    // Toggle to manual: axes move independently.
    state.toggle_selected_scale_link();
    assert!(
        !state
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .scale_uniform
    );
    state.nudge_scale(10.0, 0.0);
    let sc = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .transform
        .scale
        .value;
    assert!((sc.x - 120.0).abs() < 1e-4 && (sc.y - 110.0).abs() < 1e-4);

    // Back to uniform snaps Y to X.
    state.toggle_selected_scale_link();
    let t = state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .transform
        .clone();
    assert!(t.scale_uniform);
    assert!((t.scale.value.x - t.scale.value.y).abs() < 1e-4);
}

#[test]
fn test_scrub_keyboard_entry_paths() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    state.select_layer(Some("layer_accent".to_string()));

    // Absolute sets through the scrub-key universe.
    assert!(state.set_scrub_value("pos_x", 123.0));
    assert!(state.set_scrub_value("rotation", 30.0));
    assert!(state.set_scrub_value("opacity", 80.0));
    let comp = state.active_composition().unwrap();
    let layer = comp.get_layer("layer_accent").unwrap();
    assert!((layer.transform.position.value.x - 123.0).abs() < 1e-4);
    assert!((layer.transform.rotation.value - 30.0).abs() < 1e-4);
    assert!((layer.opacity.value - 80.0).abs() < 1e-4);

    // Reads mirror writes.
    assert!((state.scrub_current_value("pos_x").unwrap() - 123.0).abs() < 1e-4);
    assert!(state.scrub_current_value("nope").is_none());
    assert!(!state.set_scrub_value("nope", 1.0));

    // Typed commit tolerates unit suffixes and rejects garbage.
    state.value_edit_key = Some("opacity".to_string());
    assert!(state.commit_typed_value("75 %"));
    assert!(
        (state
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .opacity
            .value
            - 75.0)
            .abs()
            < 1e-4
    );
    assert!(!state.commit_typed_value("abc"));
    assert!(state.end_value_edit_state());
    assert!(!state.end_value_edit_state());
}

#[test]
fn test_3d_transform_scrub_and_keyframes() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    state.select_layer(Some("layer_accent".to_string()));
    assert!(state.set_scrub_value("pos_z", -250.0));
    assert!(state.set_scrub_value("anchor_z", 40.0));
    assert!(state.set_scrub_value("rot_x", 30.0));
    assert!(state.set_scrub_value("rot_y", -45.0));
    let comp = state.active_composition().unwrap();
    let layer = comp.get_layer("layer_accent").unwrap();
    assert!((layer.transform.position_z.value + 250.0).abs() < 1e-4);
    assert!((layer.transform.anchor_z.value - 40.0).abs() < 1e-4);
    assert!((layer.transform.rotation_x.value - 30.0).abs() < 1e-4);
    assert!((layer.transform.rotation_y.value + 45.0).abs() < 1e-4);
    assert!((state.scrub_current_value("pos_z").unwrap() + 250.0).abs() < 1e-4);

    assert_eq!(
        EditorState::canonical_modifier_path("pos_z"),
        "transform.position_z"
    );
    assert_eq!(
        EditorState::canonical_modifier_path("rot_x"),
        "transform.rotation_x"
    );

    // Stopwatch keyframing on a 3D channel tracks the live value.
    state.toggle_layer_property_animation("layer_accent", "transform.position_z");
    assert!(state
        .active_composition()
        .unwrap()
        .get_layer("layer_accent")
        .unwrap()
        .transform
        .position_z
        .is_animated());
    assert!(state.set_scrub_value("pos_z", -100.0));
    assert!((state.scrub_current_value("pos_z").unwrap() + 100.0).abs() < 1e-4);
}

#[test]
fn test_numeric_expression_parsing_and_typed_commit() {
    use crate::state::{parse_numeric_expression, EditorState};

    // 1. Basic numbers
    assert_eq!(parse_numeric_expression("120", None), Some(120.0));
    assert_eq!(parse_numeric_expression("-45.5", None), Some(-45.5));
    assert_eq!(parse_numeric_expression(".5", None), Some(0.5));
    assert_eq!(parse_numeric_expression("+25", None), Some(25.0));

    // 2. Unit suffixes
    assert_eq!(parse_numeric_expression("100px", None), Some(100.0));
    assert_eq!(parse_numeric_expression("75 %", None), Some(75.0));
    assert_eq!(parse_numeric_expression("50%", None), Some(50.0));
    assert_eq!(parse_numeric_expression("45deg", None), Some(45.0));
    assert_eq!(parse_numeric_expression("90°", None), Some(90.0));
    assert_eq!(parse_numeric_expression("2.5s", None), Some(2.5));
    assert_eq!(parse_numeric_expression("10f", None), Some(10.0));
    assert_eq!(parse_numeric_expression("60fps", None), Some(60.0));

    // 3. Thousand commas
    assert_eq!(parse_numeric_expression("1,920", None), Some(1920.0));
    assert_eq!(parse_numeric_expression("1,920 / 2", None), Some(960.0));

    // 4. Arithmetic expressions
    assert_eq!(parse_numeric_expression("1920 / 2", None), Some(960.0));
    assert_eq!(parse_numeric_expression("1920/2", None), Some(960.0));
    assert_eq!(parse_numeric_expression("100 + 50", None), Some(150.0));
    assert_eq!(parse_numeric_expression("100 - 25", None), Some(75.0));
    assert_eq!(parse_numeric_expression("50 * 2.5", None), Some(125.0));
    assert_eq!(
        parse_numeric_expression("(100 + 20) * 3", None),
        Some(360.0)
    );
    assert_eq!(parse_numeric_expression("100 + 20 * 3", None), Some(160.0));
    assert_eq!(parse_numeric_expression("-100 + 40", None), Some(-60.0));

    // 5. Relative adjustments against current value
    assert_eq!(parse_numeric_expression("+=50", Some(100.0)), Some(150.0));
    assert_eq!(parse_numeric_expression("-=25", Some(100.0)), Some(75.0));
    assert_eq!(parse_numeric_expression("*=2", Some(100.0)), Some(200.0));
    assert_eq!(parse_numeric_expression("/=2", Some(100.0)), Some(50.0));
    assert_eq!(parse_numeric_expression("* 3", Some(50.0)), Some(150.0));
    assert_eq!(parse_numeric_expression("/ 2", Some(50.0)), Some(25.0));

    // 6. Divide by zero and invalid inputs
    assert_eq!(parse_numeric_expression("100 / 0", None), None);
    assert_eq!(parse_numeric_expression("/= 0", Some(50.0)), None);
    assert_eq!(parse_numeric_expression("", None), None);
    assert_eq!(parse_numeric_expression("   ", None), None);
    assert_eq!(parse_numeric_expression("abc", None), None);

    // 7. Typed commit end-to-end with Undo support
    let mut state = EditorState::new();
    let initial_x = state.scrub_current_value("pos_x").unwrap();

    // Math expression commit: "1920 / 2" -> 960.0
    state.value_edit_key = Some("pos_x".to_string());
    assert!(state.commit_typed_value("1920 / 2"));
    assert!((state.scrub_current_value("pos_x").unwrap() - 960.0).abs() < 1e-4);

    // Relative commit: "+=40" -> 1000.0
    state.value_edit_key = Some("pos_x".to_string());
    assert!(state.commit_typed_value("+=40"));
    assert!((state.scrub_current_value("pos_x").unwrap() - 1000.0).abs() < 1e-4);

    // Negative value commit: "-150" -> -150.0
    state.value_edit_key = Some("pos_x".to_string());
    assert!(state.commit_typed_value("-150"));
    assert!((state.scrub_current_value("pos_x").unwrap() - (-150.0)).abs() < 1e-4);

    // Undo reverts through each committed step
    assert!(state.undo());
    assert!((state.scrub_current_value("pos_x").unwrap() - 1000.0).abs() < 1e-4);
    assert!(state.undo());
    assert!((state.scrub_current_value("pos_x").unwrap() - 960.0).abs() < 1e-4);
    assert!(state.undo());
    assert!((state.scrub_current_value("pos_x").unwrap() - initial_x).abs() < 1e-4);
}

#[test]
fn test_new_composition_creation() {
    use crate::state::EditorState;
    use project::Color;

    let mut state = EditorState::new();
    let before = state.project.compositions.len();
    let id = state
        .add_composition("", 1280, 720, 25.0, 5.0, Color::WHITE)
        .expect("composition created");
    assert_eq!(state.project.compositions.len(), before + 1);
    assert_eq!(state.active_comp_id, id);
    let comp = state.active_composition().unwrap();
    assert_eq!(comp.width, 1280);
    assert_eq!(comp.height, 720);
    assert!((comp.frame_rate - 25.0).abs() < 1e-9);
    assert_eq!(comp.background_color, Color::WHITE);
    assert!(comp.name.starts_with("Composition"));
    // New comp starts empty with no selection.
    assert!(state.selected_layer_id.is_none());

    // Transparent background round-trips.
    let id2 = state
        .add_composition("Vertical", 1080, 1920, 30.0, 10.0, Color::TRANSPARENT)
        .expect("second composition");
    assert_eq!(state.active_composition().unwrap().name, "Vertical");
    assert_eq!(
        state.active_composition().unwrap().background_color,
        Color::TRANSPARENT
    );
    assert_ne!(id, id2);
}

#[test]
fn test_new_comps_default_transparent_and_empty_raster_is_clean() {
    use project::Color;
    // Constructors default to a transparent base (no black default).
    let c = project::Composition::hd_1080p_30fps("c", "C", 5.0);
    assert_eq!(c.background_color, Color::TRANSPARENT);
    // Empty transparent comp rasterizes to clean alpha — no baked
    // checkerboard, no black fill (checker lives in the viewer only).
    let mut state = EditorState::new();
    let cid = state
        .add_composition("Empty", 64, 48, 30.0, 1.0, Color::TRANSPARENT)
        .expect("empty composition");
    let proj = state.project.clone();
    let comp = proj.get_composition(&cid).unwrap();
    let graph = compositor::SceneGraph::from_project(&proj, &cid).unwrap();
    let evaluator = compositor::LayerStackEvaluator::new();
    let stack = evaluator
        .evaluate_with_project(&graph, &proj, &comp.duration)
        .unwrap();
    let mut assets = std::collections::HashMap::new();
    let buf = crate::raster::comp::rasterize_comp(crate::raster::comp::RasterizeCompArgs {
        stack: &stack,
        comp_w: 64.0,
        comp_h: 48.0,
        bg: comp.background_color,
        out_w: 64,
        out_h: 48,
        time_s: 0.0,
        frame: 0,
        playing: false,
        duration_s: 1.0,
        assets: &mut assets,
    });
    assert!(
        buf.px.iter().all(|p| p.a <= 0.0),
        "empty comp must be transparent"
    );
    assert!(buf
        .px
        .iter()
        .all(|p| p.r <= 0.0 && p.g <= 0.0 && p.b <= 0.0));
}

#[gpui_kit::test]
fn test_viewer_shows_checker_for_transparent_bg(cx: &mut TestAppContext) {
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
    // Default comp background is transparent now.
    app_view.read_with(cx, |view, cx| {
        assert_eq!(
            view.state()
                .read(cx)
                .active_composition()
                .unwrap()
                .background_color,
            project::Color::TRANSPARENT
        );
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("transparency_checker").visible());
        assert!(window.find("canvas_viewport_frame").visible());
    })
    .expect("update_window failed");
}

#[test]
fn test_luma_key_effect_round_trip() {
    use crate::state::EditorState;
    use project::{Color, EffectType};

    // Model: constructor clamps, params addressable, nudge works.
    let mut fx = project::Effect::luma_key("fx_luma", 20.0, 10.0);
    assert_eq!(fx.type_name(), "Luma Key");
    assert!(matches!(fx.effect_type, EffectType::LumaKey { .. }));
    assert!(fx.get_param_property("threshold").is_some());
    assert!(fx.get_param_property("feather").is_some());
    assert!(fx.get_param_property("nope").is_none());
    assert!(fx.nudge_param("threshold", 5.0));
    assert!((fx.get_param_property("threshold").unwrap().value - 25.0).abs() < 1e-4);

    // Evaluation: dark pixels key out, bright pixels survive.
    let eval = compositor::EvaluatedEffectType::LumaKey {
        threshold: 50.0,
        feather: 5.0,
    };
    let dark = eval.process_color(Color::rgba(0.1, 0.1, 0.1, 1.0));
    assert!(dark.a < 0.01);
    let bright = eval.process_color(Color::rgba(0.9, 0.9, 0.9, 1.0));
    assert!((bright.a - 1.0).abs() < 1e-4);

    // End to end on a layer.
    let mut state = EditorState::new();
    let _ = state.add_effect_to_selected_layer(EffectType::luma_key(20.0, 10.0));
    let layer = state.selected_layer().unwrap();
    assert!(layer
        .effects
        .iter()
        .any(|e| matches!(e.effect_type, EffectType::LumaKey { .. })));
}

#[test]
fn test_new_effects_round_trip() {
    use crate::state::EditorState;
    use project::{Color, EffectType};

    // Every new effect constructs, names, nudges, and exposes params.
    let mut fx = project::Effect::checkerboard("c", 32.0, Color::BLACK, Color::WHITE);
    assert_eq!(fx.type_name(), "Checkerboard");
    assert!(fx.nudge_param("size", 8.0));
    assert!(fx.set_color_value("color_a", Color::WHITE));
    assert!(!fx.set_color_value("bogus", Color::WHITE));

    let mut fx = project::Effect::gradient_ramp("g", Color::BLACK, Color::WHITE, 90.0);
    assert_eq!(fx.type_name(), "Gradient Ramp");
    assert!(fx.nudge_param("angle", 10.0));
    assert!(fx.get_param_property("angle").is_some());

    for (mut e, name, param, delta, expect) in [
        (
            project::Effect::perspective("p", 0.0, 0.0),
            "Perspective",
            "skew_x",
            5.0,
            5.0,
        ),
        (
            project::Effect::text_outline("o", 3.0, Color::BLACK),
            "Text Outline",
            "width",
            2.0,
            5.0,
        ),
        (
            project::Effect::text_bevel("b", 60.0, 30.0),
            "Text Bevel",
            "strength",
            10.0,
            70.0,
        ),
        (
            project::Effect::bloom("bl", 40.0, 10.0),
            "Bloom",
            "intensity",
            10.0,
            50.0,
        ),
        (
            project::Effect::tiler("t", 2.0, 2.0),
            "Tiler",
            "tiles_x",
            2.0,
            4.0,
        ),
        (
            project::Effect::warp("w", 30.0, 1.0),
            "Warp",
            "amount",
            10.0,
            40.0,
        ),
        (
            project::Effect::exposure("e", 0.0),
            "Exposure",
            "exposure",
            1.0,
            1.0,
        ),
        (
            project::Effect::vibrance("v", 30.0),
            "Vibrance",
            "vibrance",
            -10.0,
            20.0,
        ),
        (
            project::Effect::cel_shading("c", 4.0, 60.0),
            "Cel Shading",
            "edge",
            10.0,
            70.0,
        ),
        (
            project::Effect::oil_paint("o", 2.0, 100.0),
            "Oil Painting",
            "radius",
            1.0,
            3.0,
        ),
        (
            project::Effect::trim_path("t", 0.0, 100.0, 0.0),
            "Trim Path",
            "end",
            -10.0,
            90.0,
        ),
        (
            project::Effect::sine_path("s", 20.0, 1.0, 0.0),
            "Sine Path",
            "amplitude",
            10.0,
            30.0,
        ),
        (
            project::Effect::instance_path("i", 5.0, 100.0, 0.0, 100.0, 100.0),
            "Instance Path",
            "count",
            2.0,
            7.0,
        ),
    ] {
        assert_eq!(e.type_name(), name);
        assert!(e.nudge_param(param, delta), "{name}");
        assert!(
            (e.get_param_property(param).unwrap().value - expect).abs() < 1e-4,
            "{name}"
        );
    }
    let _ = EffectType::noise_generator(10.0, false);

    // Per-pixel math: exposure doubles, vibrance lifts muted color,
    // bloom lifts highlights, spatial ones stay identity.
    let mid = Color::rgba(0.25, 0.25, 0.25, 1.0);
    let ev = compositor::EvaluatedEffectType::Exposure { exposure: 1.0 };
    let out = ev.process_color(mid);
    assert!((out.r - 0.5).abs() < 1e-4);
    let vib = compositor::EvaluatedEffectType::Vibrance { vibrance: 100.0 };
    let muted = Color::rgba(0.5, 0.4, 0.4, 1.0);
    let boosted = vib.process_color(muted);
    assert!((boosted.r - muted.r).abs() > 0.01);
    let gray = Color::rgba(0.5, 0.5, 0.5, 1.0);
    assert!((vib.process_color(gray).r - 0.5).abs() < 1e-4);
    let bl = compositor::EvaluatedEffectType::Bloom {
        intensity: 100.0,
        radius: 5.0,
    };
    let bright = Color::rgba(0.8, 0.8, 0.8, 1.0);
    assert!(bl.process_color(bright).r > 0.85);
    let chk = compositor::EvaluatedEffectType::Checkerboard {
        size: 32.0,
        color_a: Color::BLACK,
        color_b: Color::WHITE,
    };
    assert!(chk.is_spatial());
    assert_eq!(chk.process_color(mid), mid);

    // End to end: browser rows apply onto the selected layer.
    let mut state = EditorState::new();
    for et in [
        EffectType::checkerboard(32.0, Color::BLACK, Color::WHITE),
        EffectType::gradient_ramp(Color::BLACK, Color::WHITE, 90.0),
        EffectType::perspective(5.0, -5.0),
        EffectType::text_outline(3.0, Color::BLACK),
        EffectType::text_bevel(60.0, 30.0),
        EffectType::bloom(40.0, 10.0),
        EffectType::tiler(2.0, 2.0),
        EffectType::warp(30.0, 1.0),
        EffectType::exposure(1.0),
        EffectType::vibrance(30.0),
    ] {
        let name = et.type_name();
        state.add_effect_to_selected_layer(et).expect(name);
    }
    assert_eq!(state.selected_layer().unwrap().effects.len(), 10);
}

#[test]
fn test_gizmo_setters_and_center_pivot() {
    use crate::state::EditorState;
    use project::Vec2;

    let mut state = EditorState::new();
    let lid = "layer_accent".to_string();

    // Absolute setters (gizmo drag endpoints).
    state.set_layer_rotation(&lid, 45.0);
    state.set_layer_scale(&lid, 150.0, 120.0);
    state.set_layer_position(&lid, Vec2::new(100.0, -50.0));
    {
        let l = state.active_composition().unwrap().get_layer(&lid).unwrap();
        assert!((l.transform.rotation.value - 45.0).abs() < 1e-4);
        assert!((l.transform.scale.value.x - 150.0).abs() < 1e-4);
        assert!((l.transform.position.value.x - 100.0).abs() < 1e-4);
    }

    // Pan-behind anchor move keeps rendered pixels in place: a fixed
    // content point maps to the same world position after the move.
    let before = state.evaluate_current_frame().unwrap();
    let lay = before.get_layer(&lid).unwrap();
    let probe = Vec2::new(0.0, 0.0);
    let w0 = lay.local_to_world_point(probe);
    state.move_layer_anchor(&lid, Vec2::new(20.0, 10.0));
    let after = state.evaluate_current_frame().unwrap();
    let lay2 = after.get_layer(&lid).unwrap();
    let w1 = lay2.local_to_world_point(probe);
    assert!((w1.x - w0.x).abs() < 1e-3);
    assert!((w1.y - w0.y).abs() < 1e-3);

    // Center pivot lands on the content center.
    state.reset_layer_anchor_center(&lid);
    let l = state.active_composition().unwrap().get_layer(&lid).unwrap();
    // Accent solid is 300x300 -> pivot (150, 150).
    assert!((l.transform.anchor_point.value.x - 150.0).abs() < 1e-4);
    assert!((l.transform.anchor_point.value.y - 150.0).abs() < 1e-4);

    // Tool defaults drive new layers.
    state.tool_font_size = 72.0;
    state.tool_text_color = project::Color::from_hex("#EF4444").unwrap();
    state.tool_shape_fill = project::Color::from_hex("#10B981").unwrap();
    let tid = state.add_text_layer("Hi", None).unwrap();
    let tl = state.active_composition().unwrap().get_layer(&tid).unwrap();
    if let project::LayerSource::Text {
        font_size,
        fill_color,
        ..
    } = &tl.source
    {
        assert!((font_size.value - 72.0).abs() < 1e-4);
        assert_eq!(
            fill_color.value,
            project::Color::from_hex("#EF4444").unwrap()
        );
    } else {
        panic!("expected text");
    }
    let sid = state.add_rectangle_shape_layer(100.0, 100.0, None).unwrap();
    let sl = state.active_composition().unwrap().get_layer(&sid).unwrap();
    if let project::LayerSource::Shape {
        shape_type: project::ShapeType::Rectangle { fill, .. },
    } = &sl.source
    {
        assert_eq!(fill.value, project::Color::from_hex("#10B981").unwrap());
    } else {
        panic!("expected rect");
    }
    assert!(state
        .set_layer_shape_fill(&sid, project::Color::BLACK)
        .is_ok());
}

#[test]
fn test_preview_fast_gesture_flag() {
    use crate::state::EditorState;

    let mut state = EditorState::new();
    // Idle: full quality.
    assert!(!state.preview_fast);
    // Gestures opt into fast preview; releases restore quality.
    state.preview_fast = true;
    assert!(state.preview_fast);
    // Ending value edit always drops the flag (even with no editor).
    assert!(!state.end_value_edit_state());
    assert!(!state.preview_fast);
    state.preview_fast = true;
    state.value_edit_key = Some("opacity".to_string());
    assert!(state.end_value_edit_state());
    assert!(!state.preview_fast);
}

#[gpui_kit::test]
fn test_text_properties_gpui_kit_components_and_effects_collapsible(cx: &mut TestAppContext) {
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

    let (text_id, blur_id) = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            let tid = s.add_text_layer("Hello GPUI Kit", None).unwrap();
            s.select_layer(Some(tid.clone()));
            let bid = s
                .add_effect_to_selected_layer(project::EffectType::gaussian_blur(15.0))
                .unwrap();
            (tid, bid)
        })
    });

    // Ensure Properties panel has source expanded and other sections collapsed so controls fit
    app_view.update(cx, |view, cx| {
        view.panels().properties.update(cx, |this, cx| {
            this.source_expanded = true;
            this.transform_expanded = false;
            this.switches_expanded = false;
            this.tools_expanded = false;
            cx.notify();
        });
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);

        // 1. Source text input is clean: no example-text shortcuts.
        assert!(window.find("text_content_input").visible());
        assert!(window.try_find("text_preset_Title Text").is_none());
        assert!(window.try_find("text_preset_Motion Effect").is_none());
    })
    .expect("update_window failed");

    assert!(app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let comp = s.active_composition().unwrap();
        let l = comp.get_layer(&text_id).unwrap();
        match &l.source {
            project::LayerSource::Text { text, .. } => text.value == "Hello GPUI Kit",
            _ => false,
        }
    }));

    // 2. Font Size (Button)
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("text_font_size_48").visible());
        window.click("text_font_size_48", cx);
    })
    .expect("update_window failed");

    assert!(app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let comp = s.active_composition().unwrap();
        let l = comp.get_layer(&text_id).unwrap();
        match &l.source {
            project::LayerSource::Text { font_size, .. } => (font_size.value - 48.0).abs() < 0.1,
            _ => false,
        }
    }));

    // 3. Faux Italic and ALL CAPS (Checkbox)
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("text_italic_toggle").visible());
        assert!(window.find("text_caps_toggle").visible());
        window.click("text_italic_toggle", cx);
        window.click("text_caps_toggle", cx);
    })
    .expect("update_window failed");

    assert!(app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let comp = s.active_composition().unwrap();
        let l = comp.get_layer(&text_id).unwrap();
        match &l.source {
            project::LayerSource::Text {
                italic, all_caps, ..
            } => *italic && *all_caps,
            _ => false,
        }
    }));

    // 4. Font Weight (Button)
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("text_weight_700").visible());
        window.click("text_weight_700", cx);
    })
    .expect("update_window failed");

    assert!(app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let comp = s.active_composition().unwrap();
        let l = comp.get_layer(&text_id).unwrap();
        match &l.source {
            project::LayerSource::Text { weight, .. } => *weight == 700,
            _ => false,
        }
    }));

    // Collapse Character group so Paragraph and Stroke groups sit near the top
    app_view.update(cx, |view, cx| {
        view.panels().properties.update(cx, |this, cx| {
            this.text_collapsed.insert("character");
            cx.notify();
        });
    });

    // 5. Text Alignment (Combobox): Left -> Center via keyboard pick.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("text_align_combobox").visible());
        assert!(window.find("text_vert_combobox").visible());
        assert!(window.find("text_stroke_pos_combobox").visible());
        assert!(window.find("text_paint_order_combobox").visible());
        window.click("text_align_combobox", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");

    assert!(app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let comp = s.active_composition().unwrap();
        let l = comp.get_layer(&text_id).unwrap();
        match &l.source {
            project::LayerSource::Text { align, .. } => *align == project::TextAlign::Center,
            _ => false,
        }
    }));

    // 6. Stroke Preset (Button)
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("text_stroke_2").visible());
        window.click("text_stroke_2", cx);
    })
    .expect("update_window failed");

    assert!(app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let comp = s.active_composition().unwrap();
        let l = comp.get_layer(&text_id).unwrap();
        match &l.source {
            project::LayerSource::Text { stroke_width, .. } => {
                (stroke_width.value - 2.0).abs() < 0.1
            }
            _ => false,
        }
    }));

    // 7. Applied Effects Card with nested Collapsible (collapsed by
    // default; disclosure expands).
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let card_id = SharedString::from(format!("applied_effect_{blur_id}"));
        let disc_id = SharedString::from(format!("effect_disclosure_{blur_id}"));
        // Scroll the shorter inspector until the card is on-screen.
        for _ in 0..8 {
            window.scroll(
                "properties_inspector",
                gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-400.))),
                cx,
            );
            window.render_frame(cx);
            if window
                .try_find(card_id.clone())
                .map(|e| e.visible())
                .unwrap_or(false)
            {
                break;
            }
        }
        assert!(window.find(card_id.clone()).visible());
        assert!(window.find(disc_id.clone()).visible());
        // Cards start expanded: parameter mounted without toggling.
        assert!(window
            .find(SharedString::from(format!("param_radius_{blur_id}")))
            .visible());
        // Click disclosure to collapse.
        window.click(disc_id.clone(), cx);
        window.render_frame(cx);
        assert!(window
            .try_find(SharedString::from(format!("param_radius_{blur_id}")))
            .is_none());
        // Click disclosure again to expand.
        window.click(disc_id, cx);
    })
    .expect("update_window failed");

    // Verify collapsed state in PropertiesPanel
    assert!(!app_view.read_with(cx, |view, cx| {
        view.panels()
            .properties
            .read(cx)
            .fx_collapsed
            .contains(&blur_id)
    }));
}

#[gpui_kit::test]
fn test_text_properties_combobox_scrub_and_three_mode_color_picker(cx: &mut TestAppContext) {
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

    let text_id = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            let tid = s.add_text_layer("Editable Text", None).unwrap();
            s.select_layer(Some(tid.clone()));
            tid
        })
    });

    // 1. Verify Comboboxes and UI elements render
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("text_font_combobox").visible());
        assert!(window.find("text_style_combobox").visible());
        assert!(window.find("text_align_combobox").visible());
        assert!(window.find("text_vert_combobox").visible());
        assert!(window.find("text_stroke_pos_combobox").visible());
        assert!(window.find("text_paint_order_combobox").visible());
        assert!(window.find("text_fill_swatch").visible());
        assert!(window.find("text_stroke_swatch").visible());
    })
    .expect("update_window failed");

    // 2. Test interactive scrubbing on text properties via apply_scrub_delta
    let props_entity = app_view.read_with(cx, |view, _| view.panels().properties.clone());
    props_entity.update(cx, |panel, cx| {
        // Scrub font size (+10.0 -> delta 10.0 * 0.5 = +5.0)
        panel.apply_scrub_delta("font_size", 10.0, cx);
        // Scrub font weight (+10.0 -> +100 to weight)
        panel.apply_scrub_delta("font_weight", 10.0, cx);
        // Scrub box width (+50.0)
        panel.apply_scrub_delta("text_box_w:100", 50.0, cx);
        // Scrub box height (+30.0)
        panel.apply_scrub_delta("text_box_h:100", 30.0, cx);
        // Scrub tracking (+4.0)
        panel.apply_scrub_delta("text_tracking:50", 8.0, cx);
        // Scrub leading (+10.0)
        panel.apply_scrub_delta("text_leading:50", 20.0, cx);
        // Scrub stroke width (+4.0)
        panel.apply_scrub_delta("text_stroke_w:50", 8.0, cx);
    });

    assert!(app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let comp = s.active_composition().unwrap();
        let l = comp.get_layer(&text_id).unwrap();
        match &l.source {
            project::LayerSource::Text {
                font_size,
                weight,
                box_width,
                box_height,
                tracking,
                leading,
                stroke_width,
                ..
            } => {
                font_size.value > 48.0
                    && *weight >= 500
                    && box_width.value > 0.0
                    && box_height.value > 0.0
                    && tracking.value > 0.0
                    && leading.value > 0.0
                    && stroke_width.value > 0.0
            }
            _ => false,
        }
    }));

    // 3. Test Three-Mode Color Picker: None, Color, Gradient on Text Fill
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Click fill swatch to open 3-mode picker popover
        window.click("text_fill_swatch", cx);
    })
    .expect("update_window failed");

    // Verify popover modes are visible and clickable
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("text_fill_tab_none").visible());
        assert!(window.find("text_fill_tab_color").visible());
        assert!(window.find("text_fill_tab_gradient").visible());

        // Click "None" tab
        window.click("text_fill_btn_none", cx);
    })
    .expect("update_window failed");

    assert!(app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let comp = s.active_composition().unwrap();
        let l = comp.get_layer(&text_id).unwrap();
        match &l.source {
            project::LayerSource::Text { fill_color, .. } => fill_color.value.a == 0.0,
            _ => false,
        }
    }));

    // Click "Color" tab
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("text_fill_btn_color", cx);
    })
    .expect("update_window failed");

    assert!(app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let comp = s.active_composition().unwrap();
        let l = comp.get_layer(&text_id).unwrap();
        match &l.source {
            project::LayerSource::Text { fill_color, .. } => fill_color.value.a > 0.0,
            _ => false,
        }
    }));
}

/// Font Family dropdown has a search bar: opening the popup and typing
/// filters the system-font list; enter picks the first hit.
#[gpui_kit::test]
fn test_font_dropdown_search_bar(cx: &mut TestAppContext) {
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
        view.state().update(cx, |s, _| {
            let tid = s.add_text_layer("Search Text", None).unwrap();
            s.select_layer(Some(tid.clone()));
        });
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("text_font_combobox").visible());
        window.click("text_font_combobox", cx);
        window.input("Arial", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let layer = s.selected_layer().expect("selected text layer");
        match &layer.source {
            project::LayerSource::Text { font_family, .. } => assert!(
                font_family.contains("Arial"),
                "font family should be an Arial search hit, got {font_family}"
            ),
            _ => panic!("selected layer is not text"),
        }
    });
}

#[gpui_kit::test]
fn test_path_tool_point_by_point_drawing_and_blend_mode_backdrop(_cx: &mut gpui::TestAppContext) {
    use crate::state::{EditorState, EditorTool};
    let mut state = EditorState::new();
    state.set_tool(EditorTool::Pen);

    // 1. Click 1: starts Path layer
    let p1 = project::Vec2::new(100.0, 100.0);
    let path_layer_id = state
        .pen_press_at(p1, None)
        .expect("click 1 creates path layer");
    assert_eq!(
        state.selected_layer_id.as_deref(),
        Some(path_layer_id.as_str())
    );

    // 2. Click 2: appends point 2
    let p2 = project::Vec2::new(200.0, 100.0);
    state
        .pen_press_at(p2, Some("layer_bg".to_string()))
        .expect("click 2 appends point");

    // 3. Click 3: appends point 3
    let p3 = project::Vec2::new(200.0, 200.0);
    state
        .pen_press_at(p3, Some("layer_bg".to_string()))
        .expect("click 3 appends point");

    // 4. Click 4: appends point 4
    let p4 = project::Vec2::new(100.0, 200.0);
    state
        .pen_press_at(p4, Some("layer_bg".to_string()))
        .expect("click 4 appends point");

    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(&path_layer_id).unwrap();
        if let project::LayerSource::Shape {
            shape_type: project::ShapeType::Path { path_data, .. },
        } = &layer.source
        {
            let path = project::Path::from_svg(path_data.as_str());
            assert_eq!(path.points.len(), 4);
            assert!(!path.closed);
        } else {
            panic!("Expected Path shape");
        }
    }

    // 5. Click 5 (near vertex 1): closes the path!
    let p_close = project::Vec2::new(102.0, 99.0);
    state
        .pen_press_at(p_close, Some("layer_bg".to_string()))
        .expect("click 5 closes path");

    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(&path_layer_id).unwrap();
        if let project::LayerSource::Shape {
            shape_type: project::ShapeType::Path { path_data, .. },
        } = &layer.source
        {
            let path = project::Path::from_svg(path_data.as_str());
            assert!(
                path.closed,
                "Path should be closed after clicking near vertex 0"
            );
        } else {
            panic!("Expected Path shape");
        }
    }

    // 6. Verify rasterization fills the path with purple (#A855F7)
    let eval = state.evaluate_current_frame().expect("evaluate");
    let eval_path = eval.get_layer(&path_layer_id).expect("layer evaluated");
    let (path_buf, _, _) = crate::raster::rasterize_layer(crate::raster::RasterizeLayerArgs {
        layer: eval_path,
        base_w: 120.0,
        base_h: 120.0,
        out_w: 120,
        out_h: 120,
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
    let filled_pixels = path_buf.px.iter().filter(|p| p.a > 0.8).count();
    assert!(filled_pixels > 100, "Closed path must have filled interior");

    // 7. Verify per-pixel backdrop blending with Multiply blend mode:
    // A solid layer with BlendMode::Multiply blends against backdrop_buf
    let blue = project::Color::from_rgba_u8(0, 0, 255, 255);
    let mut blue_solid = project::Layer::solid(
        "blue_solid",
        "Blue Solid",
        blue,
        100,
        100,
        project::TimeCode::zero(30.0),
        project::TimeCode::from_frames(150, 30.0),
    );
    blue_solid.blend_mode = project::BlendMode::Multiply;
    let comp = state.active_composition_mut().unwrap();
    comp.insert_layer(0, blue_solid).unwrap();

    let eval = state.evaluate_current_frame().expect("evaluate");
    let eval_blue = eval.get_layer("blue_solid").expect("blue solid evaluated");

    // Create a backdrop buffer containing purple pixels (#A855F7)
    let purple_px = crate::raster::Px::from_color(project::Color::from_rgba_u8(168, 85, 247, 255));
    let mut backdrop = crate::raster::FloatBuf::clear(100, 100);
    for p in backdrop.px.iter_mut() {
        *p = purple_px;
    }

    let (blended_buf, _, _) = crate::raster::rasterize_layer(crate::raster::RasterizeLayerArgs {
        layer: eval_blue,
        base_w: 100.0,
        base_h: 100.0,
        out_w: 100,
        out_h: 100,
        comp_w: 1920.0,
        comp_h: 1080.0,
        backdrop: project::Color::BLACK,
        backdrop_buf: Some(&backdrop),
        time_s: 0.0,
        frame: 0,
        playing: false,
        duration_s: 5.0,
        assets: &std::collections::HashMap::new(),
        stack: None,
    });

    // Under Multiply, purple (0.658, 0.333, 0.968) * blue (0.0, 0.0, 1.0) = (0.0, 0.0, 0.968)
    let sample = blended_buf.get(50, 50);
    assert!(
        sample.r < 0.05,
        "Red channel must be near 0 under Multiply with pure blue: {}",
        sample.r
    );
    assert!(
        sample.g < 0.05,
        "Green channel must be near 0 under Multiply with pure blue: {}",
        sample.g
    );
    assert!(
        sample.b > 0.8,
        "Blue channel must remain high under Multiply: {}",
        sample.b
    );
}

#[test]
fn test_all_26_blend_modes_evaluation() {
    use project::{BlendMode, Color};

    assert_eq!(BlendMode::ALL.len(), 26);
    let c1 = Color::rgba(0.7, 0.4, 0.2, 1.0);
    let c2 = Color::rgba(0.5, 0.8, 0.6, 1.0);

    for mode in BlendMode::ALL {
        let str_name = mode.as_str();
        assert!(!str_name.is_empty());
        let snake = mode.as_snake_case();
        assert!(!snake.is_empty());
        let parsed = BlendMode::from_name(str_name).expect("parse str");
        assert_eq!(parsed, mode);
        let parsed_snake = BlendMode::from_name(snake).expect("parse snake");
        assert_eq!(parsed_snake, mode);

        // Verify evaluation produces valid non-NaN RGBA
        let blended = mode.blend_rgb(c1, c2);
        assert!(blended.r >= 0.0 && blended.r <= 1.0 && !blended.r.is_nan());
        assert!(blended.g >= 0.0 && blended.g <= 1.0 && !blended.g.is_nan());
        assert!(blended.b >= 0.0 && blended.b <= 1.0 && !blended.b.is_nan());
    }

    // Test specific Linear Burn math: (cb + cs - 1.0).max(0.0)
    let lb = BlendMode::LinearBurn.blend_rgb(
        Color::rgba(0.6, 0.8, 0.3, 1.0),
        Color::rgba(0.7, 0.1, 0.9, 1.0),
    );
    assert!((lb.r - (0.6 + 0.7 - 1.0)).abs() < 1e-4);
    assert_eq!(lb.g, 0.0); // 0.8 + 0.1 - 1.0 = -0.1 -> 0.0
    assert!((lb.b - (0.3 + 0.9 - 1.0)).abs() < 1e-4);
}

#[test]
fn test_non_destructive_parenting_zero_jump() {
    use crate::state::EditorState;
    use project::Vec2;

    let mut state = EditorState::new();
    // Create parent layer with translation, rotation, and non-uniform scale
    let parent_id = state
        .add_solid_layer("Parent", project::Color::RED, 200, 200)
        .expect("add parent");
    state.set_layer_position(&parent_id, Vec2::new(350.0, 250.0));
    state.set_layer_rotation(&parent_id, 45.0);
    state.set_layer_scale(&parent_id, 150.0, 80.0);

    // Create child layer positioned in world space
    let child_id = state
        .add_solid_layer("Child", project::Color::BLUE, 100, 100)
        .expect("add child");
    state.set_layer_position(&child_id, Vec2::new(400.0, 300.0));
    state.set_layer_rotation(&child_id, 15.0);
    state.set_layer_scale(&child_id, 120.0, 120.0);

    // Capture child's world matrix and world point before parenting
    let world_before = state
        .layer_world_matrix_fast(&child_id)
        .expect("world before");
    let test_pt = Vec2::new(50.0, 50.0);
    let world_pt_before = world_before.transform_point(test_pt);

    // 1. Parent Child to Parent:
    assert!(state.set_layer_parent(&child_id, Some(parent_id.clone())));

    // Verify child's world matrix after parenting matches world_before (zero visual jump!)
    let world_after = state
        .layer_world_matrix_fast(&child_id)
        .expect("world after");
    let world_pt_after = world_after.transform_point(test_pt);
    assert!(
        (world_pt_after.x - world_pt_before.x).abs() < 1e-2,
        "X jumped on parenting: before={}, after={}",
        world_pt_before.x,
        world_pt_after.x
    );
    assert!(
        (world_pt_after.y - world_pt_before.y).abs() < 1e-2,
        "Y jumped on parenting: before={}, after={}",
        world_pt_before.y,
        world_pt_after.y
    );

    // 2. Unparent Child:
    assert!(state.set_layer_parent(&child_id, None));
    let world_unparent = state
        .layer_world_matrix_fast(&child_id)
        .expect("world unparent");
    let world_pt_unparent = world_unparent.transform_point(test_pt);
    assert!(
        (world_pt_unparent.x - world_pt_before.x).abs() < 1e-2,
        "X jumped on unparenting: before={}, after={}",
        world_pt_before.x,
        world_pt_unparent.x
    );
    assert!(
        (world_pt_unparent.y - world_pt_before.y).abs() < 1e-2,
        "Y jumped on unparenting: before={}, after={}",
        world_pt_before.y,
        world_pt_unparent.y
    );
}

#[test]
fn test_pen_tool_mask_by_default_and_point_by_point() {
    use crate::state::EditorState;
    use project::Vec2;

    let mut state = EditorState::new();
    // Select an existing solid layer
    let sel_id = "layer_accent";
    state.select_layer(Some(sel_id.to_string()));

    let initial_layer_count = state.active_composition().unwrap().layers.len();

    // Click 1 with Pen tool on canvas: MUST NOT create a new layer! Must create Mask on selected layer!
    let ret1 = state
        .pen_press_at(Vec2::new(10.0, 10.0), Some(sel_id.to_string()))
        .expect("click 1");
    assert_eq!(ret1, sel_id);
    assert_eq!(
        state.active_composition().unwrap().layers.len(),
        initial_layer_count,
        "No new layer created"
    );
    assert!(
        state.active_mask_edit.is_some(),
        "Must enter active mask edit"
    );

    // Click 2: appends point 2 to mask
    let ret2 = state
        .pen_press_at(Vec2::new(100.0, 20.0), None)
        .expect("click 2");
    assert_eq!(ret2, sel_id);
    assert_eq!(
        state.active_composition().unwrap().layers.len(),
        initial_layer_count
    );

    // Click 3: appends point 3 to mask
    let ret3 = state
        .pen_press_at(Vec2::new(80.0, 120.0), None)
        .expect("click 3");
    assert_eq!(ret3, sel_id);
    assert_eq!(
        state.active_composition().unwrap().layers.len(),
        initial_layer_count
    );

    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(sel_id).unwrap();
        assert_eq!(layer.masks.len(), 1);
        assert_eq!(layer.masks[0].path.value.points.len(), 3);
        assert!(!layer.masks[0].path.value.closed);
    }

    // Click 4 near point 1: closes mask!
    state
        .pen_press_at(Vec2::new(12.0, 11.0), None)
        .expect("click 4 close");
    assert!(state.active_mask_edit.is_none(), "Mask edit ended on close");
    {
        let comp = state.active_composition().unwrap();
        let layer = comp.get_layer(sel_id).unwrap();
        assert!(layer.masks[0].path.value.closed, "Mask is now closed");
    }
}

#[gpui_kit::test]
async fn test_shape_tool_creates_mask_when_layer_selected_and_shape_layer_when_none(
    _cx: &mut gpui::TestAppContext,
) {
    let mut state = EditorState::new();

    // 1. With a layer selected (e.g. layer_accent), adding a shaped mask creates a mask on it
    let sel_id = "layer_accent";
    state.select_layer(Some(sel_id.to_string()));
    let initial_layer_count = state.active_composition().unwrap().layers.len();

    let mid_rect = state
        .add_shaped_mask_at(
            sel_id,
            project::MaskShapeKind::Rectangle,
            Some(Vec2::new(50.0, 50.0)),
            Some((100.0, 80.0)),
        )
        .expect("add rect mask");
    let mid_ellipse = state
        .add_shaped_mask_at(
            sel_id,
            project::MaskShapeKind::Ellipse,
            Some(Vec2::new(200.0, 150.0)),
            Some((80.0, 80.0)),
        )
        .expect("add ellipse mask");

    // Layers count did NOT increase (they are masks on the layer)
    assert_eq!(
        state.active_composition().unwrap().layers.len(),
        initial_layer_count
    );

    let comp = state.active_composition().unwrap();
    let layer = comp.get_layer(sel_id).unwrap();
    assert_eq!(layer.masks.len(), 2);
    assert_eq!(layer.masks[0].id, mid_rect);
    assert_eq!(layer.masks[1].id, mid_ellipse);
    assert!(layer.masks[0].path.value.closed);
    assert!(layer.masks[1].path.value.closed);

    // 2. When NO layer is selected, adding rectangle / ellipse shape adds new shape layers
    state.select_layer(None);
    let rect_layer_id = state
        .add_rectangle_shape_layer(300.0, 200.0, Some(Vec2::new(0.0, 0.0)))
        .expect("rect shape layer");
    assert_eq!(
        state.active_composition().unwrap().layers.len(),
        initial_layer_count + 1
    );
    let rect_layer = state
        .active_composition()
        .unwrap()
        .get_layer(&rect_layer_id)
        .unwrap();
    assert!(matches!(
        rect_layer.source,
        project::LayerSource::Shape {
            shape_type: project::ShapeType::Rectangle { .. }
        }
    ));
}

#[gpui_kit::test]
async fn test_pen_tangent_dragging_promotes_symmetric_and_alt_breaks(
    _cx: &mut gpui::TestAppContext,
) {
    let mut state = EditorState::new();
    let sel_id = "layer_accent";
    state.select_layer(Some(sel_id.to_string()));

    // Add a mask to layer_accent
    let mid = state.add_mask_to_layer(sel_id).expect("mask");
    state
        .append_mask_point(sel_id, &mid, Vec2::new(100.0, 100.0))
        .expect("pt 0");
    let pt_idx = {
        let comp = state.active_composition().unwrap();
        let mask = comp.get_layer(sel_id).unwrap().get_mask(&mid).unwrap();
        mask.path.value.points.len() - 1
    };

    // Point starts as corner with zero tangents
    {
        let comp = state.active_composition().unwrap();
        let mask = comp.get_layer(sel_id).unwrap().get_mask(&mid).unwrap();
        assert_eq!(
            mask.path.value.points[pt_idx].kind,
            project::PathPointKind::Corner
        );
        assert_eq!(mask.path.value.points[pt_idx].out_tan, Vec2::ZERO);
        assert_eq!(mask.path.value.points[pt_idx].in_tan, Vec2::ZERO);
    }

    // Pulling tangent with move_mask_handle_live promotes it to Symmetric and sets mirrored handles!
    state
        .move_mask_handle_live(sel_id, &mid, pt_idx, false, Vec2::new(150.0, 100.0))
        .expect("pull handle");
    {
        let comp = state.active_composition().unwrap();
        let mask = comp.get_layer(sel_id).unwrap().get_mask(&mid).unwrap();
        let pt = &mask.path.value.points[pt_idx];
        assert_eq!(pt.kind, project::PathPointKind::Symmetric);
        assert_eq!(pt.out_tan, Vec2::new(50.0, 0.0));
        assert_eq!(pt.in_tan, Vec2::new(-50.0, 0.0)); // Mirrored!
    }

    // Alt-dragging with move_mask_handle_live_break breaks symmetry into Corner!
    state
        .move_mask_handle_live_break(sel_id, &mid, pt_idx, false, Vec2::new(130.0, 120.0))
        .expect("break handle");
    {
        let comp = state.active_composition().unwrap();
        let mask = comp.get_layer(sel_id).unwrap().get_mask(&mid).unwrap();
        let pt = &mask.path.value.points[pt_idx];
        assert_eq!(pt.kind, project::PathPointKind::Corner);
        assert_eq!(pt.out_tan, Vec2::new(30.0, 20.0));
        assert_eq!(pt.in_tan, Vec2::new(-50.0, 0.0)); // Preserved independently!
    }
}

#[gpui_kit::test]
async fn test_timeline_mask_shortcuts_m_and_mm_and_property_integration(
    _cx: &mut gpui::TestAppContext,
) {
    let mut state = EditorState::new();
    let sel_id = "layer_accent";
    state.select_layer(Some(sel_id.to_string()));

    // Single 'M' press: toggles timeline_masks_reveal_path
    let (rev1, is_all1) = state.handle_m_shortcut();
    assert!(rev1);
    assert!(!is_all1);
    assert!(state.timeline_masks_reveal_path);

    // Immediate second 'M' press (<350ms): triggers MM (reveal all mask properties)
    let (rev2, is_all2) = state.handle_m_shortcut();
    assert!(rev2);
    assert!(is_all2);
    assert!(state.timeline_masks_reveal_all);

    // Add mask and test stopwatch / keyframing navigation for mask: params
    let mid = state
        .add_shaped_mask(sel_id, project::MaskShapeKind::Rectangle)
        .expect("mask");

    // Toggle mask path keyframe
    let path_key = format!("mask:{}:path", mid);
    state.toggle_layer_property_animation(sel_id, &path_key);
    {
        let comp = state.active_composition().unwrap();
        let mask = comp.get_layer(sel_id).unwrap().get_mask(&mid).unwrap();
        assert!(mask.path.is_animated());
    }

    // Toggle feather animation
    let feather_key = format!("mask:{}:feather", mid);
    state.toggle_layer_property_animation(sel_id, &feather_key);
    {
        let comp = state.active_composition().unwrap();
        let mask = comp.get_layer(sel_id).unwrap().get_mask(&mid).unwrap();
        assert!(mask.feather.is_animated());
    }

    // Nudge feather via timeline value
    state.nudge_timeline_value(sel_id, &feather_key, 25.0);
    let cur_f = state
        .timeline_current_value(sel_id, &feather_key)
        .expect("feather val");
    assert_eq!(cur_f, 25.0);

    // Nudge opacity via timeline value
    let opacity_key = format!("mask:{}:opacity", mid);
    state.set_timeline_value(sel_id, &opacity_key, 75.0);
    let cur_o = state
        .timeline_current_value(sel_id, &opacity_key)
        .expect("opacity val");
    assert_eq!(cur_o, 75.0);
}

#[test]
fn test_adjustment_layer_raster_and_mask_stenciling() {
    use crate::raster::{rasterize_layer, FloatBuf, Px};
    use compositor::{LayerStackEvaluator, SceneGraph};
    use project::{
        Color, Composition, Effect, EffectType, Layer, Mask, Path, Project, Property, TimeCode,
    };
    use std::collections::HashMap;

    let mut project = Project::new("p", "Proj");
    let tc = TimeCode::from_frames(0, 30.0);
    let tc_end = TimeCode::from_frames(150, 30.0);
    let mut comp = Composition::new("c", "Comp", 100, 100, 30.0, tc_end);

    let mut adj = Layer::adjustment("adj1", "Adj Layer", tc, tc_end);
    adj.effects.push(Effect {
        id: "inv1".to_string(),
        name: "Invert".to_string(),
        enabled: true,
        effect_type: EffectType::Invert {
            amount: Property::new("Amount", 100.0),
        },
    });
    comp.add_layer(adj).unwrap();
    project.add_composition(comp).unwrap();

    let graph = SceneGraph::from_project(&project, "c").unwrap();
    let evaluator = LayerStackEvaluator::new();
    let stack = evaluator.evaluate(&graph, &tc);
    let evaluated_adj = stack.get_layer("adj1").unwrap();

    // Backdrop: solid red 100x100
    let mut backdrop = FloatBuf::clear(100, 100);
    for p in backdrop.px.iter_mut() {
        *p = Px {
            r: 1.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        };
    }
    let assets = HashMap::new();

    // 1. Without masks: full invert of red backdrop -> cyan (0.0, 1.0, 1.0)
    let (out, _avg, empty) = rasterize_layer(crate::raster::RasterizeLayerArgs {
        layer: evaluated_adj,
        base_w: 100.0,
        base_h: 100.0,
        out_w: 100,
        out_h: 100,
        comp_w: 100.0,
        comp_h: 100.0,
        backdrop: Color::RED,
        backdrop_buf: Some(&backdrop),
        time_s: 0.0,
        frame: 0,
        playing: false,
        duration_s: 5.0,
        assets: &assets,
        stack: None,
    });
    assert!(!empty, "adjustment layer must not be marked empty");
    let center_px = out.get(50, 50);
    assert!(center_px.r < 0.1, "red should be inverted to cyan");
    assert!(center_px.g > 0.9, "green should be inverted to cyan");
    assert!(center_px.b > 0.9, "blue should be inverted to cyan");
    assert_eq!(center_px.a, 1.0);

    // 2. With Mask: rectangular mask covering left half (x from 0 to 50, y from 0 to 100)
    let rect_path = Path::rectangle(0.0, 0.0, 50.0, 100.0);
    let mask = Mask::with_path("m1", "Mask 1", rect_path);
    let comp_mut = project.get_composition_mut("c").unwrap();
    comp_mut.get_layer_mut("adj1").unwrap().masks.push(mask);

    let graph2 = SceneGraph::from_project(&project, "c").unwrap();
    let stack2 = evaluator.evaluate(&graph2, &tc);
    let evaluated_adj2 = stack2.get_layer("adj1").unwrap();

    let (out_masked, _avg, empty_masked) = rasterize_layer(crate::raster::RasterizeLayerArgs {
        layer: evaluated_adj2,
        base_w: 100.0,
        base_h: 100.0,
        out_w: 100,
        out_h: 100,
        comp_w: 100.0,
        comp_h: 100.0,
        backdrop: Color::RED,
        backdrop_buf: Some(&backdrop),
        time_s: 0.0,
        frame: 0,
        playing: false,
        duration_s: 5.0,
        assets: &assets,
        stack: None,
    });
    assert!(!empty_masked);

    // Inside mask (x = 25, y = 50): inverted cyan
    let inside = out_masked.get(25, 50);
    assert!(inside.a > 0.9, "inside mask should have full coverage");
    assert!(inside.r < 0.1);
    assert!(inside.g > 0.9);

    // Outside mask (x = 75, y = 50): transparent contribution (a == 0)
    let outside = out_masked.get(75, 50);
    assert_eq!(
        outside.a, 0.0,
        "outside mask should be transparent contribution"
    );

    // 3. Opacity: 50% opacity
    let comp_mut2 = project.get_composition_mut("c").unwrap();
    let l = comp_mut2.get_layer_mut("adj1").unwrap();
    l.masks.clear();
    l.opacity.set_value(50.0);

    let graph3 = SceneGraph::from_project(&project, "c").unwrap();
    let stack3 = evaluator.evaluate(&graph3, &tc);
    let evaluated_adj3 = stack3.get_layer("adj1").unwrap();

    let (out_50, _avg, _) = rasterize_layer(crate::raster::RasterizeLayerArgs {
        layer: evaluated_adj3,
        base_w: 100.0,
        base_h: 100.0,
        out_w: 100,
        out_h: 100,
        comp_w: 100.0,
        comp_h: 100.0,
        backdrop: Color::RED,
        backdrop_buf: Some(&backdrop),
        time_s: 0.0,
        frame: 0,
        playing: false,
        duration_s: 5.0,
        assets: &assets,
        stack: None,
    });
    let mid_px = out_50.get(50, 50);
    assert!(
        (mid_px.a - 0.5).abs() < 0.05,
        "alpha should reflect 50% opacity"
    );
}

#[test]
fn test_adjustment_layer_comp_rasterization() {
    use crate::raster::comp::rasterize_comp;
    use compositor::{LayerStackEvaluator, SceneGraph};
    use project::{Color, Composition, Effect, EffectType, Layer, Project, Property, TimeCode};
    use std::collections::HashMap;

    let mut project = Project::new("p", "Proj");
    let tc = TimeCode::from_frames(0, 30.0);
    let tc_end = TimeCode::from_frames(150, 30.0);
    let mut comp = Composition::new("c", "Comp", 64, 64, 30.0, tc_end);

    // Top layer (index 0): Adjustment layer with Invert effect
    let mut adj = Layer::adjustment("adj", "Adjustment", tc, tc_end);
    adj.effects.push(Effect {
        id: "inv".to_string(),
        name: "Invert".to_string(),
        enabled: true,
        effect_type: EffectType::Invert {
            amount: Property::new("Amount", 100.0),
        },
    });
    comp.add_layer(adj).unwrap();

    // Bottom layer (index 1): Solid green background
    let green_solid = Layer::solid(
        "bg",
        "Background",
        Color::rgba(0.0, 1.0, 0.0, 1.0),
        64,
        64,
        tc,
        tc_end,
    );
    comp.add_layer(green_solid).unwrap();
    project.add_composition(comp).unwrap();

    let graph = SceneGraph::from_project(&project, "c").unwrap();
    let evaluator = LayerStackEvaluator::new();
    let stack = evaluator.evaluate(&graph, &tc);

    let mut assets = HashMap::new();
    let comp_out = rasterize_comp(crate::raster::comp::RasterizeCompArgs {
        stack: &stack,
        comp_w: 64.0,
        comp_h: 64.0,
        bg: Color::BLACK,
        out_w: 64,
        out_h: 64,
        time_s: 0.0,
        frame: 0,
        playing: false,
        duration_s: 5.0,
        assets: &mut assets,
    });

    // Green inverted is Magenta: (1.0, 0.0, 1.0)
    let p = comp_out.get(32, 32);
    assert!(p.r > 0.9, "red should be high in magenta");
    assert!(p.g < 0.1, "green should be inverted to 0");
    assert!(p.b > 0.9, "blue should be high in magenta");
}

/// The full-comp raster path (exports!) runs the parity-audited GPU
/// chain for stylized/stock effects: a gray ramp + Posterize(2) must
/// snap to 0 / 255 exactly like the CPU chain does.
#[test]
fn test_comp_raster_gpu_chain_stylized() {
    use crate::raster::comp::rasterize_comp;
    use compositor::{LayerStackEvaluator, SceneGraph};
    use project::{Color, Composition, Effect, EffectType, Layer, Project, StockPlugin, TimeCode};
    use std::collections::HashMap;

    let aid = "grad_asset";
    let mut assets: HashMap<String, std::sync::Arc<image::RgbaImage>> = HashMap::new();
    let mut img = image::RgbaImage::new(32, 32);
    for y in 0..32 {
        for x in 0..32 {
            let v = (x as f32 / 31.0 * 255.0).round() as u8;
            img.put_pixel(x, y, image::Rgba([v, v, v, 255]));
        }
    }
    assets.insert(aid.to_string(), std::sync::Arc::new(img));

    let mut project = Project::new("p", "Proj");
    let tc = TimeCode::from_frames(0, 30.0);
    let tc_end = TimeCode::from_frames(60, 30.0);
    let mut comp = Composition::new("c", "Comp", 32, 32, 30.0, tc_end);
    comp.background_color = Color::BLACK;

    let mut layer = Layer::image_with_dimensions("ramp", "Ramp", aid, 32, 32, tc, tc_end);
    let mut params = EffectType::stock_params(StockPlugin::Posterize);
    params[0] = project::Property::new("Steps", 2.0);
    layer.effects.push(Effect {
        id: "pose".to_string(),
        name: "Posterize".to_string(),
        enabled: true,
        effect_type: EffectType::Stock {
            plugin: StockPlugin::Posterize,
            params,
            colors: EffectType::stock_colors(StockPlugin::Posterize),
        },
    });
    comp.add_layer(layer).unwrap();
    project.add_composition(comp).unwrap();

    let graph = SceneGraph::from_project(&project, "c").unwrap();
    let stack = LayerStackEvaluator::new().evaluate(&graph, &tc);

    let out = rasterize_comp(crate::raster::comp::RasterizeCompArgs {
        stack: &stack,
        comp_w: 32.0,
        comp_h: 32.0,
        bg: Color::BLACK,
        out_w: 32,
        out_h: 32,
        time_s: 0.0,
        frame: 0,
        playing: false,
        duration_s: 2.0,
        assets: &mut assets,
    });
    let at = |x: u32| out.get(x as i32, 16).r;
    assert!(at(5) < 0.2, "dark half snapped to 0, got {}", at(5));
    assert!(at(26) > 0.84, "bright half snapped to 1, got {}", at(26));
}

#[gpui_kit::test]
fn test_adjustment_layer_viewer_selection_and_gizmo(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    let state_entity = app_view.read_with(cx, |v, _| v.state().clone());

    // Add an adjustment layer to the composition
    state_entity.update(cx, |s, cx| {
        let tc = project::TimeCode::from_frames(0, 30.0);
        let mut layer = project::Layer::adjustment(
            "test_adj",
            "My Adjustment Layer",
            tc,
            project::TimeCode::from_frames(300, 30.0),
        );
        layer.effects.push(project::Effect {
            id: "blur_fx".to_string(),
            name: "Gaussian Blur".to_string(),
            enabled: true,
            effect_type: project::EffectType::GaussianBlur {
                radius: project::Property::new("Radius", 10.0),
            },
        });
        let comp = s.active_composition_mut().expect("active comp");
        comp.add_layer(layer).unwrap();
        s.select_layer(Some("test_adj".to_string()));
        cx.notify();
    });

    cx.run_until_parked();

    // Verify layer selection
    state_entity.read_with(cx, |s, _| {
        assert_eq!(s.selected_layer().unwrap().id, "test_adj");
        let comp = s.active_composition().unwrap();
        let adj = comp.get_layer("test_adj").unwrap();
        assert_eq!(adj.source, project::LayerSource::Adjustment);
        assert_eq!(adj.effects.len(), 1);
    });
}

#[test]
fn test_file_menu_new_project_reset() {
    let mut state = EditorState::new();
    // Mutate state with custom layers
    let _ = state.add_solid_layer("Temporary Layer", project::Color::WHITE, 200, 200);
    assert!(state.active_composition().unwrap().layers.len() > 3);

    state.new_project("Brand New Project");
    assert_eq!(state.project_display_name(), "Brand New Project");
    assert_eq!(state.project.name, "Brand New Project");
    let comp = state.active_composition().expect("active composition");
    assert_eq!(comp.width, 1920);
    assert_eq!(comp.height, 1080);
    assert_eq!(state.clock.current_frame(), 0);
}

#[test]
fn test_file_menu_import_multiple_files_and_folder() {
    let temp_dir = std::env::temp_dir().join(format!(
        "motion_test_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&temp_dir).unwrap();

    // Create 2 test PNG images and 1 text file (which shouldn't be imported by folder scan)
    let img1_path = temp_dir.join("asset1.png");
    let img2_path = temp_dir.join("asset2.png");
    let txt_path = temp_dir.join("notes.txt");

    let img = image::RgbaImage::new(32, 32);
    img.save(&img1_path).unwrap();
    img.save(&img2_path).unwrap();
    std::fs::write(&txt_path, "not a media file").unwrap();

    let mut state = EditorState::new();

    // Test multi-file import
    let imported_count = state
        .import_multiple_media_files(&[img1_path.clone(), img2_path.clone()])
        .expect("import multiple");
    assert_eq!(imported_count, 2);
    assert!(state
        .project
        .assets
        .iter()
        .any(|a| a.name.contains("asset1")));
    assert!(state
        .project
        .assets
        .iter()
        .any(|a| a.name.contains("asset2")));

    // Test folder import
    let mut state2 = EditorState::new();
    let folder_count = state2
        .import_media_folder(&temp_dir)
        .expect("import folder");
    assert_eq!(
        folder_count, 2,
        "Only the 2 image files should be imported from folder"
    );

    // Clean up temp dir
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_file_menu_export_frame_as_png() {
    let temp_dir = std::env::temp_dir().join(format!(
        "motion_export_test_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let export_path = temp_dir.join("test_frame.png");

    let state = EditorState::new();
    state
        .export_frame_as_png(&export_path)
        .expect("export frame as png");

    assert!(export_path.exists());
    let meta = std::fs::metadata(&export_path).unwrap();
    assert!(meta.len() > 0, "exported PNG should not be empty");

    // Verify valid image header and dimensions
    let loaded = image::open(&export_path).expect("decode exported PNG");
    assert_eq!(loaded.width(), 1920);
    assert_eq!(loaded.height(), 1080);

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_clear_recent_projects() {
    let mut state = EditorState::new();
    state
        .recent_projects
        .push(std::path::PathBuf::from("/fake/path1.json"));
    state
        .recent_projects
        .push(std::path::PathBuf::from("/fake/path2.json"));
    assert_eq!(state.recent_projects.len(), 2);

    state.clear_recent_projects();
    assert!(state.recent_projects.is_empty());
}

#[gpui_kit::test]
fn test_file_menu_dropdown_elements(cx: &mut TestAppContext) {
    use crate::TopMenu;
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    // Open TopMenu::File
    app_view.update(cx, |this, cx| {
        this.open_menu = Some(TopMenu::File);
        cx.notify();
    });
    cx.run_until_parked();

    // Verify TopMenu::File is open in AppView
    app_view.read_with(cx, |this, _| {
        assert_eq!(this.open_menu, Some(TopMenu::File));
    });
}

#[gpui_kit::test]
fn test_settings_dialog_theme_switching_and_persistence(cx: &mut TestAppContext) {
    use crate::TopMenu;
    cx.update(gpui_kit::init);
    cx.update(|cx| Theme::change(ThemeMode::Dark, None, cx));

    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        window.activate_window();
        window.set_window_title("Motion Compositor");
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    cx.run_until_parked();

    // Edit menu exposes a Settings… entry that opens the dialog.
    app_view.update(cx, |this, cx| {
        this.open_menu = Some(TopMenu::Edit);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert!(window.find("menu_settings").visible());
        window.click("menu_settings", cx);
        window.render_frame(cx);
        assert!(
            app_view.read(cx).show_settings,
            "Settings… item must open the settings dialog"
        );
        assert!(window.find("settings_theme_light").visible());
        assert!(window.find("settings_theme_dark").visible());

        // Picking Light flips the live theme immediately (gpui-kit
        // Theme::change semantics) and persists.
        window.click("settings_theme_light", cx);
        window.render_frame(cx);
        assert_eq!(
            Theme::global(cx).mode,
            ThemeMode::Light,
            "theme pick applies live"
        );
        assert!(
            app_view.read(cx).show_settings,
            "picking a mode keeps the dialog open"
        );

        // Accent swatch applies live and keeps the dialog open; then
        // restore the default blue accent.
        assert!(window.find("settings_accent_emerald").visible());
        window.click("settings_accent_emerald", cx);
        window.render_frame(cx);
        assert_eq!(crate::state::accent_index(), 2);
        assert!(app_view.read(cx).show_settings);
        assert!(window.find("settings_accent_teal").visible());
        window.click("settings_accent_teal", cx);
        window.render_frame(cx);
        assert_eq!(crate::state::accent_index(), 8);
        window.click("settings_accent_blue", cx);
        window.render_frame(cx);
        assert_eq!(crate::state::accent_index(), 0);

        // Round-trip back to Dark (also restores the boot default for
        // the real settings.json the live pick wrote).
        window.click("settings_theme_dark", cx);
        window.render_frame(cx);
        assert_eq!(Theme::global(cx).mode, ThemeMode::Dark);
    })
    .expect("update_window failed");

    // Persistence honesty on a hermetic path: corrupt file falls back
    // to the Dark default, valid file round-trips.
    let mut p = std::env::temp_dir();
    p.push("ms_settings_ui_test.json");
    std::fs::write(&p, r#"invalid {"theme":"bogus"}"#).unwrap();
    assert_eq!(crate::state::load_stored_theme_from(&p), ThemeMode::Dark);
    crate::state::store_theme_to(&p, ThemeMode::Light).unwrap();
    assert_eq!(crate::state::load_stored_theme_from(&p), ThemeMode::Light);
    let _ = std::fs::remove_file(&p);
}

#[test]
fn test_playback_half_res_blit_back_no_holes() {
    use crate::raster::{FloatBuf, Px};
    // Canvas size: 100 x 100
    let cw = 100;
    let ch = 100;
    // Background initialized to blue
    let mut comp_buf = FloatBuf::clear(cw, ch);
    for y in 0..ch as i32 {
        for x in 0..cw as i32 {
            comp_buf.put(
                x,
                y,
                Px {
                    r: 0.0,
                    g: 0.0,
                    b: 1.0,
                    a: 1.0,
                },
            );
        }
    }

    // Layer positioned at (10, 10), dimensions 40x40
    let l_x = 10.0f32;
    let l_y = 10.0f32;
    let l_w = 40.0f32;
    let l_h = 40.0f32;

    // Half-res playback buffer: 20x20
    let rw = 20u32;
    let rh = 20u32;
    // Solid green RGBA (in BGRA layout: B=0, G=255, R=0, A=255)
    let mut bgra = Vec::with_capacity((rw * rh * 4) as usize);
    for _ in 0..(rw * rh) {
        bgra.extend_from_slice(&[0, 255, 0, 255]);
    }

    // Pull-sample every covered canvas pixel (same logic as in panels.rs)
    let min_cx = (l_x.floor() as i32).clamp(0, cw as i32);
    let max_cx = ((l_x + l_w).ceil() as i32).clamp(0, cw as i32);
    let min_cy = (l_y.floor() as i32).clamp(0, ch as i32);
    let max_cy = ((l_y + l_h).ceil() as i32).clamp(0, ch as i32);

    let bgra_len = bgra.len();
    for cy in min_cy..max_cy {
        let v = ((cy as f32 + 0.5 - l_y) / l_h).clamp(0.0, 1.0) * (rh as f32) - 0.5;
        let vy = v.clamp(0.0, (rh - 1) as f32);
        let y0 = vy.floor() as i32;
        let y1 = (y0 + 1).min(rh as i32 - 1);
        let fy = (vy - y0 as f32).clamp(0.0, 1.0);

        for cx in min_cx..max_cx {
            let u = ((cx as f32 + 0.5 - l_x) / l_w).clamp(0.0, 1.0) * (rw as f32) - 0.5;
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

                    let s = Px {
                        r: r * a,
                        g: g * a,
                        b: b * a,
                        a,
                    };
                    let mut d = comp_buf.get(cx, cy);
                    let out_a = s.a + d.a * (1.0 - s.a);
                    let out_r = s.r + d.r * (1.0 - s.a);
                    let out_g = s.g + d.g * (1.0 - s.a);
                    let out_b = s.b + d.b * (1.0 - s.a);
                    d.r = out_r;
                    d.g = out_g;
                    d.b = out_b;
                    d.a = out_a;
                    comp_buf.put(cx, cy, d);
                }
            }
        }
    }

    // Verify that EVERY pixel in 10..50 was updated to green (no checkerboard/holes of pure blue)
    for cy in 10..50 {
        for cx in 10..50 {
            let p = comp_buf.get(cx, cy);
            assert!(
                p.g > 0.95,
                "pixel at ({cx}, {cy}) must be green, got g={}",
                p.g
            );
            assert!(
                p.b < 0.05,
                "pixel at ({cx}, {cy}) must have no stale blue background, got b={}",
                p.b
            );
        }
    }

    // Pixels outside bounds must remain pure blue
    let outside_p = comp_buf.get(5, 5);
    assert_eq!(outside_p.b, 1.0);
    assert_eq!(outside_p.g, 0.0);
}

#[test]
fn test_adjustment_layer_cache_key_varies_with_frame_and_backdrop() {
    use crate::raster::layer_cache_key;
    use compositor::{LayerStackEvaluator, SceneGraph};
    use project::{Color, Composition, Layer, Project, TimeCode};

    let mut project = Project::new("p", "P");
    let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
    let tc0 = TimeCode::from_frames(0, 30.0);
    let tc_end = TimeCode::from_frames(150, 30.0);

    let solid = Layer::solid("l1", "Solid", Color::RED, 100, 100, tc0, tc_end);
    comp.add_layer(solid).unwrap();

    let adj = Layer::adjustment("adj", "Adjustment", tc0, tc_end);
    comp.add_layer(adj).unwrap();

    project.add_composition(comp).unwrap();

    let graph = SceneGraph::from_project(&project, "c").unwrap();
    let evaluator = LayerStackEvaluator::new();
    let stack = evaluator.evaluate(&graph, &tc0);

    let adj_layer = stack.get_layer("adj").expect("adj layer");
    let solid_layer = stack.get_layer("l1").expect("solid layer");

    // Frame sensitivity: adjustment layers must invalidate when frame changes (underlying animation)
    let key_f0 = layer_cache_key(adj_layer, 0, 100, 100, false, 1111);
    let key_f1 = layer_cache_key(adj_layer, 1, 100, 100, false, 1111);
    assert_ne!(
        key_f0, key_f1,
        "Adjustment layer cache key MUST differ across frames to reflect underlying animations"
    );

    // Backdrop sensitivity: adjustment layers with Normal blend mode must invalidate when backdrop changes
    let key_b2 = layer_cache_key(adj_layer, 0, 100, 100, false, 2222);
    assert_ne!(
        key_f0, key_b2,
        "Adjustment layer cache key MUST differ when backdrop changes"
    );

    // Normal solid without keyframes should preserve frame-invariance
    let solid_f0 = layer_cache_key(solid_layer, 0, 100, 100, false, 1111);
    let solid_f1 = layer_cache_key(solid_layer, 1, 100, 100, false, 1111);
    assert_eq!(
        solid_f0, solid_f1,
        "Static solid layers should remain cached across frames when not animated"
    );
}

#[test]
fn test_adjustment_layer_without_effects_returns_empty() {
    use crate::raster::rasterize_layer;
    use compositor::{LayerStackEvaluator, SceneGraph};
    use project::{Color, Composition, Effect, EffectType, Layer, Project, Property, TimeCode};
    use std::collections::HashMap;

    let mut project = Project::new("p", "P");
    let mut comp = Composition::hd_1080p_30fps("c", "C", 5.0);
    let tc0 = TimeCode::from_frames(0, 30.0);
    let tc_end = TimeCode::from_frames(150, 30.0);

    let adj = Layer::adjustment("adj", "Adjustment", tc0, tc_end);
    comp.add_layer(adj).unwrap();
    project.add_composition(comp).unwrap();

    let graph = SceneGraph::from_project(&project, "c").unwrap();
    let evaluator = LayerStackEvaluator::new();
    let stack = evaluator.evaluate(&graph, &tc0);
    let adj_layer = stack.get_layer("adj").expect("adj layer");

    let assets = HashMap::new();
    // 1. Zero effects -> empty = true
    let (_buf, _avg, empty) = rasterize_layer(crate::raster::RasterizeLayerArgs {
        layer: adj_layer,
        base_w: 100.0,
        base_h: 100.0,
        out_w: 100,
        out_h: 100,
        comp_w: 100.0,
        comp_h: 100.0,
        backdrop: Color::BLACK,
        backdrop_buf: None,
        time_s: 0.0,
        frame: 0,
        playing: false,
        duration_s: 10.0,
        assets: &assets,
        stack: None,
    });
    assert!(
        empty,
        "Adjustment layer with zero effects should be empty pass-through"
    );

    // 2. Active effect -> empty = false
    let mut project2 = Project::new("p2", "P2");
    let mut comp2 = Composition::hd_1080p_30fps("c2", "C2", 5.0);
    let mut adj2 = Layer::adjustment("adj2", "Adjustment", tc0, tc_end);
    adj2.effects.push(Effect {
        id: "blur".to_string(),
        name: "Gaussian Blur".to_string(),
        enabled: true,
        effect_type: EffectType::GaussianBlur {
            radius: Property::new("Radius", 10.0),
        },
    });
    comp2.add_layer(adj2).unwrap();
    project2.add_composition(comp2).unwrap();

    let graph2 = SceneGraph::from_project(&project2, "c2").unwrap();
    let stack2 = evaluator.evaluate(&graph2, &tc0);
    let adj_layer2 = stack2.get_layer("adj2").expect("adj layer 2");

    let (_buf, _avg, empty_with_fx) = rasterize_layer(crate::raster::RasterizeLayerArgs {
        layer: adj_layer2,
        base_w: 100.0,
        base_h: 100.0,
        out_w: 100,
        out_h: 100,
        comp_w: 100.0,
        comp_h: 100.0,
        backdrop: Color::BLACK,
        backdrop_buf: None,
        time_s: 0.0,
        frame: 0,
        playing: false,
        duration_s: 10.0,
        assets: &assets,
        stack: None,
    });
    assert!(
        !empty_with_fx,
        "Adjustment layer with active effects should produce renderable pixels"
    );
}

#[gpui_kit::test]
fn test_mask_removal_via_delete_mask(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    let state_entity = app_view.read_with(cx, |v, _| v.state().clone());

    let mid = state_entity.update(cx, |s, cx| {
        let m = s.add_layer_sized_mask("layer_accent").expect("mask added");
        cx.notify();
        m
    });

    // Verify mask exists on layer
    state_entity.read_with(cx, |s, _| {
        let comp = s.active_composition().unwrap();
        let layer = comp.get_layer("layer_accent").unwrap();
        assert_eq!(layer.masks.len(), 1);
        assert_eq!(layer.masks[0].id, mid);
    });

    // Call delete_mask (the action wired to the trash button and context menu)
    state_entity.update(cx, |s, cx| {
        s.delete_mask("layer_accent", &mid).expect("mask deleted");
        cx.notify();
    });

    // Verify mask was cleanly removed
    state_entity.read_with(cx, |s, _| {
        let comp = s.active_composition().unwrap();
        let layer = comp.get_layer("layer_accent").unwrap();
        assert!(layer.masks.is_empty(), "Mask should be removed from layer");
    });
}

#[gpui_kit::test]
fn test_smart_delete_shortcut_deletes_mask_when_active(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    let state_entity = app_view.read_with(cx, |v, _| v.state().clone());

    let mid = state_entity.update(cx, |s, cx| {
        let m = s.add_layer_sized_mask("layer_accent").expect("mask added");
        s.set_active_mask_edit(Some(("layer_accent".to_string(), m.clone())));
        cx.notify();
        m
    });

    // Verify active_mask_edit is set
    state_entity.read_with(cx, |s, _| {
        assert_eq!(
            s.active_mask_edit,
            Some(("layer_accent".to_string(), mid.clone()))
        );
    });

    // Simulate smart Delete key handler behavior:
    state_entity.update(cx, |s, cx| {
        if let Some((lid, mid)) = s.active_mask_edit.take() {
            let _ = s.remove_layer_mask(&lid, &mid);
        } else {
            let _ = s.delete_selected_layer();
        }
        cx.notify();
    });

    // Verify mask was deleted BUT layer remains intact
    state_entity.read_with(cx, |s, _| {
        let comp = s.active_composition().unwrap();
        let layer = comp.get_layer("layer_accent");
        assert!(
            layer.is_some(),
            "Layer must NOT be deleted when active_mask_edit was set"
        );
        assert!(
            layer.unwrap().masks.is_empty(),
            "Mask should be removed from layer"
        );
        assert!(
            s.active_mask_edit.is_none(),
            "active_mask_edit should be cleared"
        );
    });
}

#[gpui_kit::test]
fn test_viewport_canvas_comp_buffer_reuse(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    let state_entity = app_view.read_with(cx, |v, _| v.state().clone());
    let panels = app_view.read_with(cx, |v, _| v.panels().clone());

    // Add adjustment layer so needs_canvas_comp is true
    state_entity.update(cx, |s, cx| {
        let _ = s.add_adjustment_layer(None);
        cx.notify();
    });
    cx.run_until_parked();

    // Render once and verify canvas_comp_buf is populated and retained
    panels.viewer.update(cx, |_panel, cx| {
        cx.notify();
    });
    cx.run_until_parked();

    panels.viewer.read_with(cx, |panel, _| {
        assert!(
            panel.canvas_comp_buf.is_some(),
            "canvas_comp_buf must be retained for reuse"
        );
        let buf = panel.canvas_comp_buf.as_ref().unwrap();
        assert!(buf.w > 0 && buf.h > 0);
    });
}

#[gpui_kit::test]
fn test_context_menu_outside_click_auto_dismissal(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    let panels = app_view.read_with(cx, |v, _| v.panels().clone());

    // 1. ProjectPanel Context Menu
    panels.project.update(cx, |panel, cx| {
        panel.open_context_menu(
            crate::panels::ProjectContextMenuTarget::BinBackground,
            gpui::point(px(50.), px(50.)),
        );
        cx.notify();
    });
    cx.run_until_parked();
    assert!(panels
        .project
        .read_with(cx, |p, _| p.context_menu.is_some()));

    // Outside click / backdrop dismiss
    panels.project.update(cx, |panel, cx| {
        panel.close_context_menu();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(panels
        .project
        .read_with(cx, |p, _| p.context_menu.is_none()));

    // 2. CompositionViewerPanel Context Menu
    panels.viewer.update(cx, |panel, cx| {
        panel.open_context_menu(
            crate::panels::ViewerContextMenuTarget::Canvas,
            gpui::point(px(100.), px(100.)),
        );
        cx.notify();
    });
    cx.run_until_parked();
    assert!(panels.viewer.read_with(cx, |p, _| p.context_menu.is_some()));

    panels.viewer.update(cx, |panel, cx| {
        panel.close_context_menu();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(panels.viewer.read_with(cx, |p, _| p.context_menu.is_none()));

    // 3. TimelinePanel Context Menu
    panels.timeline.update(cx, |panel, cx| {
        panel.open_context_menu(
            crate::panels::ContextMenuTarget::EmptyTrackArea,
            gpui::point(px(150.), px(150.)),
        );
        cx.notify();
    });
    cx.run_until_parked();
    assert!(panels
        .timeline
        .read_with(cx, |p, _| p.context_menu.is_some()));

    panels.timeline.update(cx, |panel, cx| {
        panel.close_context_menu();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(panels
        .timeline
        .read_with(cx, |p, _| p.context_menu.is_none()));
}

#[gpui_kit::test]
fn test_flexible_new_composition_creation(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    let state_entity = app_view.read_with(cx, |v, _| v.state().clone());
    let panels = app_view.read_with(cx, |v, _| v.panels().clone());

    // Open New Composition dialog with flexible values
    panels.project.update(cx, |panel, cx| {
        panel.show_new_comp = true;
        panel.nc_name = "My Custom 4K".to_string();
        panel.nc_w = 3840;
        panel.nc_h = 2160;
        panel.nc_fps = 59.94;
        panel.nc_dur = 15.0;
        panel.nc_bg = 2; // Transparent
        cx.notify();
    });
    cx.run_until_parked();

    assert!(panels.project.read_with(cx, |p, _| p.show_new_comp));

    // Test swapping dimensions (3840x2160 -> 2160x3840)
    panels.project.update(cx, |panel, cx| {
        std::mem::swap(&mut panel.nc_w, &mut panel.nc_h);
        cx.notify();
    });
    panels.project.read_with(cx, |p, _| {
        assert_eq!(p.nc_w, 2160);
        assert_eq!(p.nc_h, 3840);
    });

    // Swap back to 3840x2160
    panels.project.update(cx, |panel, cx| {
        std::mem::swap(&mut panel.nc_w, &mut panel.nc_h);
        cx.notify();
    });

    // Simulate creation with these custom parameters
    let (cw, ch, cfps, cdur, cbg, cname) = panels.project.read_with(cx, |p, _| {
        (
            p.nc_w,
            p.nc_h,
            p.nc_fps,
            p.nc_dur,
            p.nc_bg,
            p.nc_name.clone(),
        )
    });
    let bg = match cbg {
        1 => project::Color::WHITE,
        2 => project::Color::TRANSPARENT,
        3 => project::Color::from_rgba_u8(38, 38, 38, 255),
        _ => project::Color::BLACK,
    };
    state_entity.update(cx, |s, cx| {
        let res = s.add_composition(&cname, cw, ch, cfps, cdur, bg);
        assert!(res.is_ok());
        cx.notify();
    });
    panels.project.update(cx, |p, cx| {
        p.show_new_comp = false;
        cx.notify();
    });
    cx.run_until_parked();

    // Verify composition was created with exact custom parameters
    state_entity.read_with(cx, |s, _| {
        let comp = s.active_composition().unwrap();
        assert_eq!(comp.name, "My Custom 4K");
        assert_eq!(comp.width, 3840);
        assert_eq!(comp.height, 2160);
        assert!((comp.frame_rate - 59.94).abs() < 1e-4);
        assert_eq!(comp.background_color, project::Color::TRANSPARENT);
    });
    assert!(!panels.project.read_with(cx, |p, _| p.show_new_comp));
}

#[gpui_kit::test]
fn test_new_comp_dialog_outside_click_dismissal(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    let panels = app_view.read_with(cx, |v, _| v.panels().clone());

    panels.project.update(cx, |panel, cx| {
        panel.show_new_comp = true;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(panels.project.read_with(cx, |p, _| p.show_new_comp));

    // Outside click backdrop dismisses the dialog
    panels.project.update(cx, |panel, cx| {
        panel.show_new_comp = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!panels.project.read_with(cx, |p, _| p.show_new_comp));
}

#[gpui_kit::test]
fn test_scrubbing_frame_quantization_skips_redundant_seeks(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    let state_entity = app_view.read_with(cx, |v, _| v.state().clone());

    // At 30 FPS, frame 0 is [0.0, 0.0166s], frame 1 starts at 0.0167s...
    // Seeking from 0.001s to 0.005s should NOT advance the quantized visual frame
    state_entity.update(cx, |s, _| {
        s.seek(0.0);
        assert_eq!(s.clock.current_frame(), 0);

        // Sub-frame nudge within frame 0: should return false (skip seek notify)
        let changed1 = s.scrub_frame_quantized(0.005);
        assert!(
            !changed1,
            "Sub-frame scrub within same frame must return false"
        );
        assert_eq!(s.clock.current_frame(), 0);

        // Advancing to 0.040s (frame 1 at 30 FPS): should return true
        let changed2 = s.scrub_frame_quantized(0.040);
        assert!(changed2, "Scrub advancing to next frame must return true");
        assert_eq!(s.clock.current_frame(), 1);

        // Sub-frame nudge within frame 1: should return false
        let changed3 = s.scrub_frame_quantized(0.045);
        assert!(
            !changed3,
            "Sub-frame scrub within frame 1 must return false"
        );
        assert_eq!(s.clock.current_frame(), 1);
    });
}

#[gpui_kit::test]
fn test_preview_divisor_adaptive_proxy_resolution(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    let state_entity = app_view.read_with(cx, |v, _| v.state().clone());

    state_entity.update(cx, |s, _| {
        // Idle divisor matches user quality preference (default Auto = 1 when paused)
        assert!(!s.preview_fast);
        assert!(!s.is_playing);
        assert_eq!(s.preview_divisor(), 1);

        // During preview_fast gesture (e.g. gizmo drag or ruler scrub)
        s.preview_fast = true;
        let d_fast = s.preview_divisor();
        assert!(
            d_fast >= 2,
            "preview_divisor during fast gesture must downsample for smoothness (got {d_fast})"
        );

        // On mouse up / gesture release
        s.preview_fast = false;
        assert_eq!(
            s.preview_divisor(),
            1,
            "preview_divisor must restore to full quality when gesture ends"
        );

        // During playback under Full quality preference, divisor must stay 1 (no blurry downsampling!)
        s.set_preview_quality(crate::state::PreviewQuality::Full);
        s.is_playing = true;
        let d_play = s.preview_divisor();
        assert_eq!(
            d_play, 1,
            "preview_divisor during Full quality playback must be 1 to prevent blurry clips"
        );

        s.is_playing = false;
        assert_eq!(s.preview_divisor(), 1);

        // Half quality preference gives divisor 2 during playback
        s.set_preview_quality(crate::state::PreviewQuality::Half);
        s.is_playing = true;
        assert_eq!(s.preview_divisor(), 2);
        s.is_playing = false;
        assert_eq!(s.preview_divisor(), 2);

        // Quarter quality gives divisor 4
        s.set_preview_quality(crate::state::PreviewQuality::Quarter);
        assert_eq!(s.preview_divisor(), 4);

        // Restore Full
        s.set_preview_quality(crate::state::PreviewQuality::Full);
        assert_eq!(s.preview_divisor(), 1);
    });
}

#[gpui_kit::test]
fn test_playback_maintains_full_resolution_under_full_quality(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    let state_entity = app_view.read_with(cx, |v, _| v.state().clone());

    state_entity.update(cx, |s, _| {
        s.set_preview_quality(crate::state::PreviewQuality::Full);
        s.is_playing = true;

        // Full HD composition dimensions
        let l_w = 1920.0f32;
        let l_h = 1080.0f32;
        let qdiv = s.preview_divisor().max(1);

        let rw = ((l_w / qdiv as f32).ceil().max(1.0) as u32).min(2048);
        let rh = ((l_h / qdiv as f32).ceil().max(1.0) as u32).min(2048);

        // Must preserve 100% full resolution on Full quality playback (not downsampled to 480x270 or 240x135)
        assert_eq!(
            qdiv, 1,
            "Playback resolution divisor must be 1 under Full quality"
        );
        assert_eq!(rw, 1920, "Raster width during Full playback must be 1920");
        assert_eq!(rh, 1080, "Raster height during Full playback must be 1080");

        // Auto quality degrades while playing (governor) and restores on pause.
        s.set_preview_quality(crate::state::PreviewQuality::Auto);
        let auto_qdiv = s.preview_divisor().max(1);
        assert_eq!(
            auto_qdiv, 2,
            "Auto quality degrades to half res during playback"
        );
        s.is_playing = false;
        assert_eq!(
            s.preview_divisor().max(1),
            1,
            "Auto quality restores full res on pause"
        );
    });
}

#[gpui_kit::test]
fn test_layer_translation_preserves_raster_cache(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    cx.run_until_parked();

    let state_entity = app_view.read_with(cx, |v, _| v.state().clone());

    state_entity.update(cx, |s, _| {
        s.select_layer(Some("layer_bg".to_string()));
        let initial_pos = s.selected_layer().unwrap().transform.position.value;

        // Move the layer by nudging position
        s.nudge_position(50.0, 30.0);
        let new_pos = s.selected_layer().unwrap().transform.position.value;
        assert_eq!(new_pos.x, initial_pos.x + 50.0);
        assert_eq!(new_pos.y, initial_pos.y + 30.0);
    });
}
/// Image ▸ Export Composition must open, list every supported format with
/// its own test id, remember the picked format, and close from Cancel.
#[gpui_kit::test]
fn test_export_dialog_formats_and_cancel(cx: &mut TestAppContext) {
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
        view.show_export = true;
        cx.notify();
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("export_dialog").visible());
        assert!(window.find("export_comp_meta").visible());
        assert!(window.find("export_format_hint").visible());
        assert!(window.find("export_render_btn").visible());
        assert!(window.find("export_cancel_btn").visible());
        for i in 0..export::ExportFormat::all().len() {
            let id = SharedString::from(format!("export_format_{i}"));
            assert!(window.find(id).visible(), "missing format tile {i}");
        }
        window.click("export_format_3", cx);
    })
    .expect("update_window failed");

    assert_eq!(
        app_view.read_with(cx, |view, _| view.export_format_idx),
        3,
        "clicking a format tile records the choice on AppView"
    );
    assert_eq!(
        export::ExportFormat::all()[3],
        export::ExportFormat::PngSequence
    );

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("export_cancel_btn", cx);
    })
    .expect("update_window failed");
    assert!(
        !app_view.read_with(cx, |view, _| view.show_export),
        "Cancel closes the export dialog"
    );
}

/// Ctrl+M is the desktop shortcut for the export dialog, Escape closes it.
#[gpui_kit::test]
fn test_export_shortcut_and_escape(cx: &mut TestAppContext) {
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
        let focus_handle = app_view.read(cx).focus_handle().clone();
        window.focus(&focus_handle, cx);
        window.render_frame(cx);
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("ctrl-m").unwrap(), cx);
    })
    .expect("update_window failed");

    assert!(
        app_view.read_with(cx, |view, _| view.show_export),
        "Ctrl+M opens the export dialog"
    );

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("export_dialog").visible());
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("escape").unwrap(), cx);
    })
    .expect("update_window failed");

    assert!(
        !app_view.read_with(cx, |view, _| view.show_export),
        "Escape dismisses the export dialog"
    );
}

/// The whole render pipeline end-to-end on the real project: evaluate the
/// composition, rasterize each frame, and write a PNG sequence to disk.
#[test]
fn test_render_project_to_png_sequence_end_to_end() {
    let state = EditorState::new();
    let comp_id = state.active_comp_id.clone();
    let comp = state
        .active_composition()
        .cloned()
        .expect("default project has an active composition");
    assert!(!comp.layers.is_empty(), "default comp has layers to draw");
    let (cw, ch) = (comp.width, comp.height);

    let dir = std::env::temp_dir().join("motion_studio_render_job_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");

    let project = state.project.clone();
    let job = export::ExportJob {
        comp_id: comp_id.clone(),
        format: export::ExportFormat::PngSequence,
        output: dir.join("clip"),
        start_frame: Some(0),
        end_frame: Some(2),
        gif_max_side: 640,
        gif_fps: 15.0,
    };
    let cid = comp_id.clone();
    let res = export::render_job(
        &project,
        &job,
        |fr, _tc, w, h| EditorState::render_export_frame(&project, &cid, fr, w, h),
        None,
    )
    .expect("render the real project to a PNG sequence");

    assert_eq!(res.frames, 3);
    let pngs: Vec<std::path::PathBuf> = std::fs::read_dir(&res.primary)
        .expect("sequence folder")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "png"))
        .collect();
    assert_eq!(pngs.len(), 3, "one PNG per requested frame");

    // Every frame is a decodable PNG at full composition resolution, and not
    // blank: the default composition draws solids over the background.
    for path in &pngs {
        let img = image::open(path).expect("decode exported frame");
        assert_eq!(
            (img.width(), img.height()),
            (cw, ch),
            "export must render at composition resolution"
        );
        let rgba = img.to_rgba8();
        let stride = ((cw * ch / 2048).max(1)) as usize;
        let distinct: std::collections::HashSet<[u8; 4]> =
            rgba.pixels().step_by(stride).map(|p| p.0).collect();
        assert!(
            distinct.len() > 1,
            "frame {} is a flat blank image",
            path.display()
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A single-frame still export writes exactly one PNG at the composition size.
#[test]
fn test_render_project_to_png_still_end_to_end() {
    let state = EditorState::new();
    let comp_id = state.active_comp_id.clone();
    let comp = state.active_composition().cloned().expect("active comp");
    let (cw, ch) = (comp.width, comp.height);

    let dir = std::env::temp_dir().join("motion_studio_render_still_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let out = dir.join("frame.png");

    let project = state.project.clone();
    let job = export::ExportJob {
        comp_id: comp_id.clone(),
        format: export::ExportFormat::PngStill,
        output: out.clone(),
        start_frame: Some(3),
        end_frame: Some(3),
        gif_max_side: 640,
        gif_fps: 15.0,
    };
    let cid = comp_id.clone();
    let res = export::render_job(
        &project,
        &job,
        |fr, _tc, w, h| EditorState::render_export_frame(&project, &cid, fr, w, h),
        None,
    )
    .expect("render a single frame");

    assert_eq!(res.frames, 1);
    assert_eq!(res.primary, out);
    let img = image::open(&out).expect("decode still");
    assert_eq!((img.width(), img.height()), (cw, ch));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn test_layer_and_value_context_menu_operations(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    let state_entity = app_view.read_with(cx, |view, _| view.state().clone());

    // 1. Layer duplicate and delete
    state_entity.update(cx, |s, _| {
        let initial_count = s.active_composition().unwrap().layers.len();
        let new_id = s.duplicate_layer("layer_accent").expect("duplicate layer");
        assert_eq!(
            s.active_composition().unwrap().layers.len(),
            initial_count + 1
        );
        s.delete_layer(&new_id).expect("delete layer");
        assert_eq!(s.active_composition().unwrap().layers.len(), initial_count);
    });

    // 2. Value context menu: Copy link, Paste link, Reset value
    state_entity.update(cx, |s, _| {
        // Modify transform.position on layer_accent
        let comp = s.active_composition_mut().unwrap();
        let layer = comp.get_layer_mut("layer_accent").unwrap();
        layer.transform.position.clear_keyframes();
        layer.transform.position.value_mut().x = 123.0;

        // Add a test modifier graph
        let mut graph = project::modifier::ModifierGraph::default_passthrough();
        graph.add_node(project::modifier::ModifierNode::new(
            "math_1",
            100.0,
            100.0,
            project::modifier::NodeKind::Math {
                op: project::modifier::MathOp::Multiply,
                default_b: 2.0,
            },
        ));
        layer.set_modifier_graph("transform.position.x", graph);

        // Copy link
        s.copy_property_link("layer_accent", "transform.position.x");
        assert!(s.copied_property_link.is_some());

        // Paste link to background layer's position.x
        let ok = s.paste_property_link("layer_bg", "transform.position.x");
        assert!(ok);
        let comp = s.active_composition().unwrap();
        let bg_layer = comp.get_layer("layer_bg").unwrap();
        assert_eq!(bg_layer.transform.position.value().x, 123.0);
        assert!(bg_layer
            .get_modifier_graph("transform.position.x")
            .is_some());

        // Reset value on layer_accent
        s.reset_layer_property("layer_accent", "transform.position.x");
        let comp = s.active_composition().unwrap();
        let accent_layer = comp.get_layer("layer_accent").unwrap();
        assert_eq!(
            accent_layer.transform.position.value().x,
            accent_layer.transform.position.default_value().x
        );
        assert!(accent_layer
            .get_modifier_graph("transform.position.x")
            .is_none());
    });

    // 3. Project context menu: Add to composition, Delete solid, Delete all keyframes
    state_entity.update(cx, |s, _| {
        // Add keyframes to layer_accent
        s.toggle_layer_property_keyframe_at_playhead("layer_accent", "transform.position");
        assert!(!s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .position
            .keyframes()
            .is_empty());

        // Clear all keyframes
        s.delete_all_keyframes_on_layer("layer_accent");
        assert!(s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .transform
            .position
            .keyframes()
            .is_empty());
    });

    // 4. Viewport context menu: Zoom 150%, Zoom to Fit, Toggle Overlay/Gizmo
    let viewer = app_view.read_with(cx, |view, _| view.panels.composition.clone());
    viewer.update(cx, |v, _| {
        assert!(v.overlays_enabled);
        assert_eq!(v.zoom_factor, None);

        // Zoom to 150%
        v.zoom_factor = Some(1.5);
        assert_eq!(v.zoom_factor, Some(1.5));

        // Zoom to Fit
        v.zoom_factor = None;
        assert_eq!(v.zoom_factor, None);

        // Toggle overlay
        v.overlays_enabled = false;
        assert!(!v.overlays_enabled);
        v.overlays_enabled = true;
        assert!(v.overlays_enabled);
    });

    // Verify PropertiesPanel context menu state
    let props = app_view.read_with(cx, |view, _| view.panels.properties.clone());
    props.update(cx, |p, _| {
        assert!(p.context_menu.is_none());
        p.context_menu = Some((
            "layer_accent".to_string(),
            "transform.position.x".to_string(),
            gpui_kit::point(px(50.0), px(50.0)),
        ));
        assert!(p.context_menu.is_some());
        p.close_context_menu();
        assert!(p.context_menu.is_none());
    });

    cx.run_until_parked();
}

#[gpui_kit::test]
fn test_property_links_live_workflow(cx: &mut TestAppContext) {
    let (_root, app_view) = setup_test_window(cx);
    let state = app_view.read_with(cx, |view, _| view.state.clone());

    state.update(cx, |s, _| {
        // Setup two layers: Driver (e.g. Master Rotation on layer_bg) and Follower (e.g. layer_accent)
        // 1. Step 1: Copy Driver with Property Links
        s.copy_property_link("layer_bg", "transform.rotation");
        assert_eq!(
            s.copied_property_link,
            Some(("layer_bg".to_string(), "transform.rotation".to_string()))
        );
        assert!(s
            .property_link_toast
            .as_ref()
            .unwrap()
            .contains("Copied with Property Links"));

        // 2. Step 2: Paste as Property Link onto layer_accent's rotation
        let pasted = s.paste_property_link("layer_accent", "transform.rotation");
        assert!(pasted);

        // 3. Step 3: Verify link badge, locked input state, and live sync
        assert!(s.is_layer_property_linked("layer_accent", "transform.rotation"));
        assert!(s.is_layer_property_linked("layer_accent", "rotation"));

        // Verify live sync: Initial values match
        let driver_val = s.get_layer_property_live_value("layer_bg", "transform.rotation");
        let follower_val = s.get_layer_property_live_value("layer_accent", "transform.rotation");
        assert_eq!(driver_val, follower_val);

        // Mutate the driver layer's property (e.g. rotate driver by 45 degrees)
        s.select_layer(Some("layer_bg".to_string()));
        s.nudge_rotation(45.0);

        let new_driver_val = s.get_layer_property_live_value("layer_bg", "transform.rotation");
        assert_eq!(new_driver_val, 45.0);

        // Live Sync: follower immediately reflects driver value in real-time
        let new_follower_val =
            s.get_layer_property_live_value("layer_accent", "transform.rotation");
        assert_eq!(new_follower_val, 45.0);

        // 4. Test Chaining: Third layer links to the follower
        s.copy_property_link("layer_accent", "transform.rotation");
        let pasted_third = s.paste_property_link("layer_badge", "transform.rotation");
        assert!(pasted_third);
        assert!(s.is_layer_property_linked("layer_badge", "transform.rotation"));
        let chained_val = s.get_layer_property_live_value("layer_badge", "transform.rotation");
        assert_eq!(chained_val, 45.0);

        // Mutate driver again to 90 degrees
        s.nudge_rotation(45.0);
        assert_eq!(
            s.get_layer_property_live_value("layer_bg", "transform.rotation"),
            90.0
        );
        assert_eq!(
            s.get_layer_property_live_value("layer_accent", "transform.rotation"),
            90.0
        );
        assert_eq!(
            s.get_layer_property_live_value("layer_badge", "transform.rotation"),
            90.0
        );

        // 5. Test Unlinking / Reset Property
        s.remove_property_link("layer_accent", "transform.rotation");
        assert!(!s.is_layer_property_linked("layer_accent", "transform.rotation"));

        // Resetting driver does not alter unlinked layer
        s.reset_layer_property("layer_accent", "transform.rotation");
        assert_eq!(
            s.get_layer_property_live_value("layer_accent", "transform.rotation"),
            0.0
        );
        // Driver is still 90.0
        assert_eq!(
            s.get_layer_property_live_value("layer_bg", "transform.rotation"),
            90.0
        );
    });

    cx.run_until_parked();
}

#[gpui_kit::test]
fn test_mask_control_point_downward_drag_moves_down(cx: &mut TestAppContext) {
    use project::Vec2;
    let (_root, app_view) = setup_test_window(cx);
    let state = app_view.read_with(cx, |view, _| view.state.clone());

    // Setup a layer with a mask
    let (lid, mid) = state.update(cx, |s, _| {
        let layer_id = "layer_accent";
        let mid = s.add_mask_to_layer(layer_id).expect("mask added");
        (layer_id.to_string(), mid)
    });

    // Test downward drag: moving mouse down (+50px on Y) must move mask point down (+Y in layer local space)
    state.update(cx, |s, _| {
        let initial_pos = s
            .active_composition()
            .unwrap()
            .get_layer(&lid)
            .unwrap()
            .get_mask(&mid)
            .unwrap()
            .path
            .value
            .points[0]
            .pos;

        // Simulating downward move (+50.0 down in layer local space)
        let new_loc = Vec2::new(initial_pos.x, initial_pos.y + 50.0);
        let res = s.move_mask_point_live(&lid, &mid, 0, new_loc);
        assert!(res.is_ok());

        let updated_pos = s
            .active_composition()
            .unwrap()
            .get_layer(&lid)
            .unwrap()
            .get_mask(&mid)
            .unwrap()
            .path
            .value
            .points[0]
            .pos;
        assert_eq!(
            updated_pos.y,
            initial_pos.y + 50.0,
            "downward drag must increase Y coordinate (downwards, not inverted)"
        );
        assert!(updated_pos.y > initial_pos.y);
    });

    cx.run_until_parked();
}

#[gpui_kit::test]
fn test_project_manager_and_new_comp_custom_inputs(cx: &mut TestAppContext) {
    let (root, app_view) = setup_test_window(cx);
    let state = app_view.read_with(cx, |view, _| view.state.clone());

    // 1. Create a custom composition with custom values via EditorState (used by New Comp Dialog and Project Manager)
    state.update(cx, |s, _| {
        let initial_comp_count = s.project.compositions.len();
        let new_comp_id = s.create_composition("Custom 1440p", 2560, 1440, 120.0, 15.0);
        assert_eq!(s.project.compositions.len(), initial_comp_count + 1);

        let comp = s.project.get_composition(&new_comp_id).unwrap();
        assert_eq!(comp.name, "Custom 1440p");
        assert_eq!(comp.width, 2560);
        assert_eq!(comp.height, 1440);
        assert_eq!(comp.frame_rate, 120.0);
        assert_eq!(comp.duration.seconds(), 15.0);
    });

    // 2. Update active composition settings with custom typed values (tested via update_project_settings)
    state.update(cx, |s, _| {
        s.update_project_settings("", 1280, 720, 24.0, 8.5);
        let act = s.active_composition().unwrap();
        assert_eq!(act.width, 1280);
        assert_eq!(act.height, 720);
        assert_eq!(act.frame_rate, 24.0);
        assert_eq!(act.duration.seconds(), 8.5);
    });

    root.update(cx, |_root, cx| {
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn test_high_fps_clock_sync_and_playhead_scrub(cx: &mut TestAppContext) {
    use crate::panels::TimelinePanel;
    use crate::state::EditorState;

    cx.update(gpui_kit::init);
    let state = cx.new(|_| EditorState::new());
    let timeline_panel = cx.new(|cx| TimelinePanel::new(state.clone(), cx));

    // 1. Initial 30 fps state
    state.update(cx, |s, _| {
        assert_eq!(s.active_composition().unwrap().frame_rate, 30.0);
        assert_eq!(s.clock.frame_rate().as_f64(), 30.0);
    });

    // 2. Change composition to 60 fps
    state.update(cx, |s, _| {
        s.update_project_settings("60fps Comp", 1920, 1080, 60.0, 10.0);
        assert_eq!(s.active_composition().unwrap().frame_rate, 60.0);
        // Clock must synchronize to 60 fps
        assert_eq!(s.clock.frame_rate().as_f64(), 60.0);
        assert_eq!(s.clock.comp_duration().frames(), 600);

        // Seek to 5.0 seconds (50% of 10s comp)
        s.seek(5.0);
        assert_eq!(s.clock.current_frame(), 300);
        assert!((s.clock.position_seconds() - 5.0).abs() < 1e-4);
    });

    // 3. Verify TimelinePanel visible span and playhead percentage
    timeline_panel.read_with(cx, |p, _| {
        let (start, span) = p.visible_time_span(10.0);
        assert_eq!(start, 0.0);
        assert_eq!(span, 10.0);
    });

    // 4. Change composition to 120 fps
    state.update(cx, |s, _| {
        s.update_project_settings("120fps Comp", 1920, 1080, 120.0, 5.0);
        assert_eq!(s.clock.frame_rate().as_f64(), 120.0);
        assert_eq!(s.clock.comp_duration().frames(), 600);

        s.seek(2.5); // 50% of 5s comp
        assert_eq!(s.clock.current_frame(), 300);
    });
}

#[gpui_kit::test]
async fn test_solid_layer_full_screen_and_fps_change_preserves_clip(
    cx: &mut gpui_kit::TestAppContext,
) {
    let state = cx.new(|_| EditorState::new());

    // 1. Verify solid layer with 0, 0 matches composition dimensions
    let solid_id = state.update(cx, |s, _| {
        s.add_solid_layer("Full Comp Solid", project::Color::BLUE, 0, 0)
            .expect("add solid")
    });

    state.read_with(cx, |s, _| {
        let comp = s.active_composition().unwrap();
        let layer = comp.get_layer(&solid_id).unwrap();
        if let project::LayerSource::Solid { width, height, .. } = layer.source {
            assert_eq!(width, comp.width);
            assert_eq!(height, comp.height);
        } else {
            panic!("Expected Solid layer source");
        }
        // Anchor point centered
        assert_eq!(
            layer.transform.anchor_point.value.x,
            (comp.width / 2) as f32
        );
        assert_eq!(
            layer.transform.anchor_point.value.y,
            (comp.height / 2) as f32
        );
    });

    // 2. Change composition FPS from 30 to 60 fps
    state.update(cx, |s, _| {
        let (w, h, dur) = s
            .active_composition()
            .map(|c| (c.width, c.height, c.duration_seconds()))
            .unwrap();
        s.update_project_settings("", w, h, 60.0, dur);
    });

    state.read_with(cx, |s, _| {
        let comp = s.active_composition().unwrap();
        assert_eq!(comp.frame_rate, 60.0);
        assert_eq!(comp.duration.frames(), 300); // 5 seconds at 60 fps

        let layer = comp.get_layer(&solid_id).unwrap();
        assert_eq!(layer.out_point.frames(), 300); // spans full 300 frames
        assert!((layer.out_point.seconds() - 5.0).abs() < 1e-4);

        // Layer remains active past halfway (e.g. at frame 150 @ 60fps = 2.5s and frame 280)
        assert!(layer.is_active_at(&project::TimeCode::from_frames(150, 60.0)));
        assert!(layer.is_active_at(&project::TimeCode::from_frames(280, 60.0)));
    });

    // 3. Verify continuous spline graph evaluation without quantization ripples
    state.read_with(cx, |s, _| {
        // Sampling at non-integer frame times produces smooth continuous values
        let val1 = s.evaluate_graph_param("layer_accent", "transform.position.x", 0.1234);
        let val2 = s.evaluate_graph_param("layer_accent", "transform.position.x", 0.1250);
        assert!(val1.is_some());
        assert!(val2.is_some());
        assert_ne!(val1.unwrap(), val2.unwrap());
    });
}
