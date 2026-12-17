// Split from main_tests.rs (shared helpers + uses stay in the parent).
use super::*;
use crate::state::EditorState;
use crate::AppView;
use gpui_kit::component::dock::{DockPlacement, PanelId};
use gpui_kit::component::{ActiveTheme, Root, Theme, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{px, size, Action as _, AppContext as _, Entity, SharedString, TestAppContext};
use project::modifier::ConstantMode;
use project::Vec2;

#[test]
fn test_widget_state_commits() {
    use crate::state::EditorState;
    use project::{EffectType, ShaderParam, ShaderParamType, ShaderParamValue};
    use std::collections::HashMap;

    let mut state = EditorState::new();
    state.select_layer(Some("layer_accent".to_string()));
    // ShaderLab with a Vec2 + an Enum param (constructed directly).
    let fx = state
        .add_effect_to_selected_layer(EffectType::ShaderLab {
            source: String::new(),
            params: vec![
                ShaderParam {
                    name: "offset".to_string(),
                    label: "Offset".to_string(),
                    param_type: ShaderParamType::Vec2,
                    default: ShaderParamValue::Vec2([1.0, 2.0]),
                    min: None,
                    max: None,
                    step: None,
                    group: None,
                },
                ShaderParam {
                    name: "mode".to_string(),
                    label: "Mode".to_string(),
                    param_type: ShaderParamType::Enum {
                        options: vec!["Soft".to_string(), "Hard".to_string()],
                    },
                    default: ShaderParamValue::Int(0),
                    min: None,
                    max: None,
                    step: None,
                    group: None,
                },
            ],
            values: HashMap::new(),
            compile_error: None,
        })
        .unwrap();
    // Linked nudge moves every component together (step 0.05).
    state.nudge_shaderlab_linked(&fx, "offset", 1.0).unwrap();
    // Linked typed entry sets every component at once.
    state
        .set_shaderlab_all_components(&fx, "offset", 5.0)
        .unwrap();
    {
        let comp = state.active_composition().unwrap();
        let eff = comp
            .get_layer("layer_accent")
            .unwrap()
            .get_effect(&fx)
            .unwrap();
        let resolved: HashMap<_, _> = eff.resolved_shader_values().into_iter().collect();
        assert_eq!(resolved["offset"], ShaderParamValue::Vec2([5.0, 5.0]));
    }
    // Enum declaration + commit by index.
    {
        let comp = state.active_composition().unwrap();
        let eff = comp
            .get_layer("layer_accent")
            .unwrap()
            .get_effect(&fx)
            .unwrap();
        let p = eff
            .shader_params()
            .unwrap()
            .iter()
            .find(|p| p.name == "mode")
            .unwrap();
        assert_eq!(p.param_type.widget_kind(), project::WidgetKind::Dropdown);
    }
    state.set_shaderlab_param(&fx, "mode", 1.0).unwrap();
    {
        let comp = state.active_composition().unwrap();
        let eff = comp
            .get_layer("layer_accent")
            .unwrap()
            .get_effect(&fx)
            .unwrap();
        let resolved: HashMap<_, _> = eff.resolved_shader_values().into_iter().collect();
        assert_eq!(resolved["mode"], ShaderParamValue::Int(1));
    }
    // Gradient pair commit is a single call (reverse + presets).
    let ramp = state
        .add_effect_to_selected_layer(EffectType::gradient_ramp(
            project::Color::BLACK,
            project::Color::WHITE,
            90.0,
        ))
        .unwrap();
    state
        .set_effect_color_pair(
            "layer_accent",
            &ramp,
            &[
                ("color_a", project::Color::RED),
                ("color_b", project::Color::BLUE),
            ],
        )
        .unwrap();
    {
        let comp = state.active_composition().unwrap();
        let eff = comp
            .get_layer("layer_accent")
            .unwrap()
            .get_effect(&ramp)
            .unwrap();
        assert_eq!(eff.stock_color("color_a"), None);
        match &eff.effect_type {
            EffectType::GradientRamp {
                color_a, color_b, ..
            } => {
                assert_eq!(color_a.value, project::Color::RED);
                assert_eq!(color_b.value, project::Color::BLUE);
            }
            other => panic!("expected ramp, got {other:?}"),
        }
    }
    // Checkbox commit path.
    let noise = state
        .add_effect_to_selected_layer(EffectType::noise_generator(50.0, false))
        .unwrap();
    state.toggle_noise_monochrome(&noise).unwrap();
    assert!(matches!(
        &state
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .get_effect(&noise)
            .unwrap()
            .effect_type,
        EffectType::NoiseGenerator { monochrome, .. } if monochrome.value
    ));
}

#[gpui_kit::test]
fn test_widget_dropdown_open_pick(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    use project::{EffectType, ShaderParam, ShaderParamType, ShaderParamValue};
    use std::collections::HashMap;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    let handle = cx.open_window(size(px(1280.), px(900.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    let eff = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            s.select_layer(Some("layer_accent".to_string()));
            s.add_effect_to_selected_layer(EffectType::ShaderLab {
                source: String::new(),
                params: vec![
                    ShaderParam {
                        name: "offset".to_string(),
                        label: "Offset".to_string(),
                        param_type: ShaderParamType::Vec2,
                        default: ShaderParamValue::Vec2([1.0, 2.0]),
                        min: None,
                        max: None,
                        step: None,
                        group: None,
                    },
                    ShaderParam {
                        name: "mode".to_string(),
                        label: "Mode".to_string(),
                        param_type: ShaderParamType::Enum {
                            options: vec![
                                "Soft".to_string(),
                                "Hard".to_string(),
                                "Glow".to_string(),
                            ],
                        },
                        default: ShaderParamValue::Int(0),
                        min: None,
                        max: None,
                        step: None,
                        group: None,
                    },
                ],
                values: HashMap::new(),
                compile_error: None,
            })
            .unwrap()
        })
    });
    // Collapse the other inspector cards so the effect rows sit
    // on-screen (off-viewport elements can't take test clicks).
    app_view.update(cx, |view, cx| {
        view.panels().properties.update(cx, |this, cx| {
            this.source_expanded = false;
            this.transform_expanded = false;
            this.switches_expanded = false;
            this.tools_expanded = false;
            cx.notify();
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Cards start expanded.
        window.render_frame(cx);
        // Vec widget: link pill + per-component rows.
        assert!(window
            .find(SharedString::from(format!("vec_link_{eff}_offset")))
            .visible());
        assert!(window
            .find(SharedString::from(format!("shader_param_{eff}_offset_0")))
            .visible());
        // Kit Select: click the trigger, arrow to Glow, confirm.
        let trigger = SharedString::from(format!("shader_enum_{eff}_mode"));
        assert!(window.find(trigger.clone()).visible());
        window.click(trigger, cx);
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    // Pick committed Glow (index 2).
    app_view.read_with(cx, |view, cx| {
        let s = view.state().read(cx);
        let eff_ref = s
            .active_composition()
            .unwrap()
            .get_layer("layer_accent")
            .unwrap()
            .get_effect(&eff)
            .unwrap();
        let resolved: HashMap<_, _> = eff_ref.resolved_shader_values().into_iter().collect();
        assert_eq!(resolved["mode"], ShaderParamValue::Int(2));
    });
}

#[gpui_kit::test]
fn test_tiler_enum_and_mirror_widgets(cx: &mut TestAppContext) {
    // Tiler Layout/Cell Comboboxes + Mirror checkbox: keyboard pick
    // commits through the generic enum/bool setters.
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
    let tiler = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            s.select_layer(Some("layer_accent".to_string()));
            s.add_effect_to_selected_layer(project::EffectType::tiler(2.0, 2.0))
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
    let mode_trigger = SharedString::from(format!("fx_enum_{tiler}_mode"));
    let cell_trigger = SharedString::from(format!("fx_enum_{tiler}_cell"));
    let mirror_toggle = SharedString::from(format!("fx_bool_mirror_{tiler}"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Cards start expanded.
        window.render_frame(cx);
        assert!(window.find(mode_trigger.clone()).visible());
        assert!(window.find(cell_trigger.clone()).visible());
        assert!(window.find(mirror_toggle.clone()).visible());
        // Layout: Grid -> Radial (second option).
        window.click(mode_trigger.clone(), cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    assert!(app_view.read_with(cx, |view, cx| {
        matches!(
            view.state()
                .read(cx)
                .active_composition()
                .unwrap()
                .get_layer("layer_accent")
                .unwrap()
                .get_effect(&tiler)
                .unwrap()
                .effect_type,
            project::EffectType::Tiler {
                mode: project::TileMode::Radial,
                ..
            }
        )
    }));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Mirror checkbox toggles on.
        window.click(mirror_toggle.clone(), cx);
    })
    .expect("update_window failed");
    assert!(app_view.read_with(cx, |view, cx| {
        matches!(
            &view.state().read(cx).active_composition().unwrap()
                .get_layer("layer_accent").unwrap()
                .get_effect(&tiler).unwrap().effect_type,
            project::EffectType::Tiler { mirror, .. } if mirror.value
        )
    }));
}

#[gpui_kit::test]
fn test_widget_gradient_and_checkbox(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    cx.update(gpui_kit::init);
    let mut app_view_entity = None;
    // Tall window: the ramp card now carries center/radius/dither rows,
    // so the noise disclosure must stay on-screen to click.
    let handle = cx.open_window(size(px(1280.), px(1100.)), |window, cx| {
        window.activate_window();
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app_view = app_view_entity.expect("AppView created");
    let (ramp, noise) = app_view.update(cx, |view, cx| {
        view.state().update(cx, |s, _| {
            s.select_layer(Some("layer_accent".to_string()));
            let ramp = s
                .add_effect_to_selected_layer(project::EffectType::gradient_ramp(
                    project::Color::BLACK,
                    project::Color::WHITE,
                    90.0,
                ))
                .unwrap();
            let noise = s
                .add_effect_to_selected_layer(project::EffectType::noise_generator(50.0, false))
                .unwrap();
            (ramp, noise)
        })
    });
    // Collapse the other inspector cards so the effect rows sit
    // on-screen (off-viewport elements can't take test clicks).
    app_view.update(cx, |view, cx| {
        view.panels().properties.update(cx, |this, cx| {
            this.source_expanded = false;
            this.transform_expanded = false;
            this.switches_expanded = false;
            this.tools_expanded = false;
            cx.notify();
        });
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Cards start expanded.
        window.render_frame(cx);
        // Gradient editor: stops, reverse, selected-stop wheel.
        window.render_frame(cx);
        assert!(window
            .find(SharedString::from(format!("gradient_stop0_{ramp}")))
            .visible());
        assert!(window
            .find(SharedString::from(format!("gradient_stop1_{ramp}")))
            .visible());
        assert!(window
            .find(SharedString::from(format!("gradient_reverse_{ramp}")))
            .visible());
        // The wheel row can lag a frame or two behind the inspector
        // scroll layout under machine load; require visibility within
        // a few rendered frames instead of a single snapshot.
        let wheel_id = SharedString::from(format!("fx_wheel_btn_color_a_{ramp}"));
        let mut wheel_visible = false;
        for _ in 0..5 {
            window.render_frame(cx);
            if window
                .try_find(wheel_id.clone())
                .map(|e| e.visible())
                .unwrap_or(false)
            {
                wheel_visible = true;
                break;
            }
        }
        assert!(
            wheel_visible,
            "fx_wheel_btn_color_a never became visible across 5 frames. bounds={:?} viewport={:?}",
            window.try_find(wheel_id).map(|e| e.bounds()),
            window.viewport_size()
        );
        // Checkbox for the boolean.
        assert!(window
            .find(SharedString::from(format!("fx_bool_monochrome_{noise}")))
            .visible());
    })
    .expect("update_window failed");
}
