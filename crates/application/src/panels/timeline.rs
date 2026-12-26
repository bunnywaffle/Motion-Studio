// Split from panels.rs (Phase 3): shared helpers stay in mod.rs.
use super::*;
use crate::state::{AnimationPreset, EasingPreset, EditorState, GraphSeries, KeyEase};
use gpui_kit::assets::IconName;
use gpui_kit::base::IndexPath;
use gpui_kit::base::{h_flex, v_flex, Positioner, StyledExt, TestSupportExt};
use gpui_kit::component::button::Button;
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::Sizable;
use project::{BlendMode, Color, TimeCode, TrackMatteMode};
use std::collections::HashMap;
use std::collections::HashSet;

// Layer-row helpers (moved from the presets/timeline seam during the split).
// --- 5. Timeline Panel ---

/// Track-matte option labels in Combobox order.
pub(crate) const TRACK_MATTE_OPTIONS: [&str; 5] = [
    "No Matte",
    "Alpha Matte",
    "Alpha Invert",
    "Luma Matte",
    "Luma Invert",
];

/// Parse a [`TRACK_MATTE_OPTIONS`] label back into a mode.
pub(crate) fn track_matte_from_label(name: &str) -> TrackMatteMode {
    match name {
        "Alpha Matte" => TrackMatteMode::Alpha,
        "Alpha Invert" => TrackMatteMode::AlphaInverted,
        "Luma Matte" => TrackMatteMode::Luma,
        "Luma Invert" => TrackMatteMode::LumaInverted,
        _ => TrackMatteMode::None,
    }
}

/// Label for a track-matte mode (matches [`TRACK_MATTE_OPTIONS`]).
pub(crate) fn track_matte_label(mode: TrackMatteMode) -> &'static str {
    match mode {
        TrackMatteMode::None => "No Matte",
        TrackMatteMode::Alpha => "Alpha Matte",
        TrackMatteMode::AlphaInverted => "Alpha Invert",
        TrackMatteMode::Luma => "Luma Matte",
        TrackMatteMode::LumaInverted => "Luma Invert",
    }
}

/// Index of a track-matte mode in [`TRACK_MATTE_OPTIONS`].
pub(crate) fn track_matte_index(mode: TrackMatteMode) -> usize {
    match mode {
        TrackMatteMode::None => 0,
        TrackMatteMode::Alpha => 1,
        TrackMatteMode::AlphaInverted => 2,
        TrackMatteMode::Luma => 3,
        TrackMatteMode::LumaInverted => 4,
    }
}

/// Shared Combobox commit paths (Properties panel + timeline rows): each is
/// one undo step plus a notify.
pub(crate) fn apply_blend_mode_option(
    state: &Entity<EditorState>,
    lid: &str,
    name: &str,
    cx: &mut App,
) {
    if let Some(&bm) = project::BlendMode::ALL.iter().find(|b| b.as_str() == name) {
        state.update(cx, |s, cx| {
            s.set_layer_blend_mode(lid, bm);
            cx.notify();
        });
    }
}

/// Shared Combobox commit path for track-matte options.
pub(crate) fn apply_track_matte_option(
    state: &Entity<EditorState>,
    lid: &str,
    name: &str,
    cx: &mut App,
) {
    let mode = track_matte_from_label(name);
    state.update(cx, |s, cx| {
        s.set_layer_track_matte(lid, mode, None);
        cx.notify();
    });
}

/// Shared Combobox commit path for parent options. `option` is either
/// `"None (unparent)"` or `"{name} ({id})"`; candidates resolve ids.
pub(crate) fn apply_parent_option(
    state: &Entity<EditorState>,
    lid: &str,
    option: &str,
    candidates: &[(String, String)],
    cx: &mut App,
) {
    let parent_id = if option == "None (unparent)" {
        None
    } else {
        candidates
            .iter()
            .find(|(cid, cname)| format!("{cname} ({cid})") == option)
            .map(|(cid, _)| cid.clone())
    };
    state.update(cx, |s, cx| {
        s.set_layer_parent(lid, parent_id);
        cx.notify();
    });
}

/// Candidate parents for a layer (every layer except itself and its
/// descendants, which would cycle), as `(id, name)` in layer order.
pub(crate) fn parent_candidates(state: &EditorState, lid: &str) -> Vec<(String, String)> {
    let Some(comp) = state.active_composition() else {
        return Vec::new();
    };
    let mut forbidden = vec![lid.to_string()];
    let mut stack = vec![lid.to_string()];
    while let Some(id) = stack.pop() {
        for child in comp.get_children(&id) {
            forbidden.push(child.id.clone());
            stack.push(child.id.clone());
        }
    }
    comp.layers
        .iter()
        .filter(|l| !forbidden.contains(&l.id))
        .map(|l| (l.id.clone(), l.name.clone()))
        .collect()
}

/// Re-sync a retained Combobox to the model index (undo / other-panel
/// edits). Converges in one pass with no event loop: no-op when the
/// displayed value already matches, so open menus are never yanked.
pub(crate) fn sync_combo_selection(
    cb: &Entity<ComboboxState<SearchableVec<String>>>,
    want_idx: usize,
    want_label: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let cur = cb.read(cx).selected_value().map(|v| v.to_string());
    if cur.as_deref() != Some(want_label) {
        cb.update(cx, |s, cx| {
            s.set_selected_indices(vec![IndexPath::new(want_idx)], window, cx);
        });
    }
}

/// Font weight for a style option label (style Combobox commit path).
pub(crate) fn font_weight_from_label(name: &str) -> u16 {
    match name {
        "Medium" => 500,
        "SemiBold" => 600,
        "Bold" => 700,
        "Black" => 900,
        _ => 400,
    }
}

/// Index of a weight in the font style Combobox options.
pub(crate) fn font_style_index(weight: u16) -> usize {
    match weight {
        w if w < 450 => 0,
        w if w < 550 => 1,
        w if w < 650 => 2,
        w if w < 800 => 3,
        _ => 4,
    }
}

struct TimelineStopwatchNavArgs<'a> {
    state: &'a Entity<EditorState>,
    layer_id: &'a str,
    prop_path: &'a str,
    is_animated: bool,
    has_kf_at_playhead: bool,
    has_prev_kf: bool,
    has_next_kf: bool,
    cx: &'a App,
}

fn timeline_stopwatch_nav(args: TimelineStopwatchNavArgs<'_>) -> Div {
    let TimelineStopwatchNavArgs {
        state,
        layer_id,
        prop_path,
        is_animated,
        has_kf_at_playhead,
        has_prev_kf,
        has_next_kf,
        cx,
    } = args;
    let s_toggle = state.clone();
    let s_prev = state.clone();
    let s_kf = state.clone();
    let s_next = state.clone();
    let lid1 = layer_id.to_string();
    let lid2 = layer_id.to_string();
    let lid3 = layer_id.to_string();
    let lid4 = layer_id.to_string();
    // Owned paths: effect rows pass `effect:<fx_id>:<param>` (the timeline
    // used to pass bare `effect:<param>` with no id, so effect stopwatches,
    // diamonds, and prev/next nav silently no-op'd).
    let p_toggle = prop_path.to_string();
    let p_prev = prop_path.to_string();
    let p_kf = prop_path.to_string();
    let p_next = prop_path.to_string();
    let id_path = prop_path.to_string();

    let stopwatch_btn = div()
        .cursor_pointer()
        .p_0p5()
        .rounded_sm()
        .hover(|s| s.bg(cx.theme().muted))
        .text_color(if is_animated {
            ae::fog().into()
        } else {
            cx.theme().muted_foreground
        })
        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
            s_toggle.update(cx, |s, cx| {
                s.toggle_layer_property_animation(&lid1, &p_toggle);
                cx.notify();
            });
        })
        .child(icon_box(IconName::Timer));

    let nav = h_flex()
        .gap_0p5()
        .items_center()
        .child(
            div()
                .cursor_pointer()
                .px_0p5()
                .text_xs()
                .text_color(if has_prev_kf {
                    cx.theme().foreground
                } else {
                    cx.theme().muted_foreground.opacity(0.3)
                })
                .hover(|s| s.bg(cx.theme().muted))
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    if has_prev_kf {
                        s_prev.update(cx, |s, cx| {
                            s.seek_previous_keyframe(&lid2, &p_prev);
                            cx.notify();
                        });
                    }
                })
                .child("◂"),
        )
        .child(
            div()
                .id(SharedString::from(format!(
                    "timeline_kf_{layer_id}_{id_path}"
                )))
                .test_support()
                .cursor_pointer()
                .px_0p5()
                .text_xs()
                .text_color(if has_kf_at_playhead {
                    ae::mist().into()
                } else {
                    cx.theme().muted_foreground
                })
                .hover(|s| s.text_color(ae::white()))
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    s_kf.update(cx, |s, cx| {
                        // After Effects behavior: the diamond always works.
                        // When the stopwatch is off, this records the first
                        // keyframe and enables animation for the property.
                        s.toggle_layer_keyframe_at_current_time(&lid3, &p_kf);
                        cx.notify();
                    });
                })
                .child("◆"),
        )
        .child(
            div()
                .cursor_pointer()
                .px_0p5()
                .text_xs()
                .text_color(if has_next_kf {
                    cx.theme().foreground
                } else {
                    cx.theme().muted_foreground.opacity(0.3)
                })
                .hover(|s| s.bg(cx.theme().muted))
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    if has_next_kf {
                        s_next.update(cx, |s, cx| {
                            s.seek_next_keyframe(&lid4, &p_next);
                            cx.notify();
                        });
                    }
                })
                .child("▸"),
        );

    h_flex()
        .gap_1()
        .items_center()
        .child(stopwatch_btn)
        .child(nav)
}

struct TimelineKeyframeLaneArgs<'a> {
    layer_id: &'a str,
    prop_path: &'a str,
    keyframe_times: &'a [f64],
    visible_span: (f64, f64),
    current_time_secs: f64,
    fps: f64,
    playhead_percent: f32,
    panel_entity: &'a Entity<TimelinePanel>,
    _state: &'a Entity<EditorState>,
    sel_keys: &'a [(String, String, f64)],
    tl_marquee: Option<TlMarquee>,
    tl_geom: (f32, f32),
    cx: &'a App,
}

fn timeline_keyframe_lane(args: TimelineKeyframeLaneArgs<'_>) -> impl IntoElement {
    let TimelineKeyframeLaneArgs {
        layer_id,
        prop_path,
        keyframe_times,
        visible_span,
        current_time_secs,
        fps,
        playhead_percent,
        panel_entity,
        _state,
        sel_keys,
        tl_marquee,
        tl_geom,
        cx,
    } = args;
    let (t_start, visible_duration) = visible_span;
    let p_lane_geom = panel_entity.clone();
    let p_lane_down = panel_entity.clone();
    let lid_lane = layer_id.to_string();
    let path_lane = prop_path.to_string();
    let tol = 0.5 / fps.max(1.0);
    let is_member = |t: f64| {
        sel_keys
            .iter()
            .any(|s| s.0 == layer_id && s.1 == prop_path && (s.2 - t).abs() <= tol)
    };
    let mut lane = div()
        .id(SharedString::from(format!(
            "tl_lane_{}_{}",
            layer_id,
            prop_path.replace('.', "_")
        )))
        .test_support()
        .flex_1()
        .h(px(24.))
        .relative()
        .overflow_hidden()
        .border_b_1()
        .border_color(cx.theme().border.opacity(0.3))
        .on_prepaint(move |bounds, _window, cx| {
            p_lane_geom.update(cx, |this, _cx| {
                this.tl_lane_x = bounds.origin.x / px(1.0);
                this.tl_lane_w = bounds.size.width / px(1.0);
            });
        })
        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
            // Diamonds bubble through here: a live keyframe drag means a
            // diamond won the press — never marquee on top of it.
            if p_lane_down.read(cx).keyframe_drag.is_some() {
                return;
            }
            let mx = event.position.x / px(1.0);
            let add = event.modifiers.shift;
            p_lane_down.update(cx, |this, cx| {
                this.tl_marquee = Some(TlMarquee {
                    layer_id: lid_lane.clone(),
                    path: path_lane.clone(),
                    t_start,
                    duration: visible_duration,
                    x0: mx,
                    x1: mx,
                    add,
                });
                cx.notify();
            });
        });

    lane = lane.child(
        div()
            .absolute()
            .top(px(11.))
            .left_0()
            .right_0()
            .h(px(1.))
            .bg(cx.theme().border.opacity(0.15)),
    );

    for &t in keyframe_times {
        let percent = (((t - t_start) / visible_duration.max(0.001)) * 100.0) as f32;
        if percent < -5.0 || percent > 105.0 {
            continue;
        }
        let is_at_playhead = (t - current_time_secs).abs() < (0.5 / fps);
        let selected = is_member(t);
        let p_drag = panel_entity.clone();
        let lid_drag = layer_id.to_string();
        let path_drag = prop_path.to_string();
        let p_rclick = panel_entity.clone();
        let lid_rclick = layer_id.to_string();
        let path_rclick = prop_path.to_string();

        lane = lane.child(
            div()
                .id(SharedString::from(format!(
                    "tl_kf_{}_{}_{}",
                    layer_id,
                    prop_path.replace('.', "_"),
                    (t * 100.0) as i64
                )))
                .test_support()
                .absolute()
                .top(px(4.))
                .left(relative(percent / 100.0))
                .ml(px(-6.))
                .w(px(12.))
                .h(px(14.))
                .cursor_col_resize()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .font_bold()
                .text_color(if selected {
                    ae::white()
                } else if is_at_playhead {
                    ae::amber()
                } else {
                    ae::accent()
                })
                .hover(|s| s.text_color(ae::white()))
                .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                    let mx = event.position.x / px(1.0);
                    let add = event.modifiers.shift;
                    p_drag.update(cx, |this, cx| {
                        let one = (lid_drag.clone(), path_drag.clone(), t);
                        let member = |s: &(String, String, f64)| {
                            s.0 == one.0 && s.1 == one.1 && (s.2 - t).abs() <= tol
                        };
                        let mut sel = this.graph_sel_keys.clone();
                        // Shift toggles without dragging; plain press keeps
                        // a member set (multi-move armed) or selects one.
                        let mut start_drag = true;
                        if add {
                            if let Some(pos) = sel.iter().position(&member) {
                                sel.remove(pos);
                                start_drag = false;
                            } else {
                                sel.push(one.clone());
                            }
                        } else if !sel.iter().any(&member) {
                            sel = vec![one.clone()];
                        }
                        let followers = sel
                            .iter()
                            .filter(|s| !member(s))
                            .map(|s| (s.0.clone(), s.1.clone(), s.2, s.2))
                            .collect();
                        this.graph_sel_keys = sel;
                        if start_drag {
                            this.keyframe_drag = Some(TimelineKeyframeDrag {
                                layer_id: lid_drag.clone(),
                                prop_path: path_drag.clone(),
                                original_time_s: t,
                                current_time_s: t,
                                initial_mouse_x: mx,
                                moved: false,
                                followers,
                            });
                        }
                        cx.notify();
                    });
                })
                .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                    let pos = event.position;
                    p_rclick.update(cx, |this, cx| {
                        // Right-click selects the key when it is not part of
                        // the selection, so the menu always acts on a
                        // selected key.
                        let one = (lid_rclick.clone(), path_rclick.clone(), t);
                        let member = |s: &(String, String, f64)| {
                            s.0 == one.0 && s.1 == one.1 && (s.2 - t).abs() <= tol
                        };
                        if !this.graph_sel_keys.iter().any(&member) {
                            this.graph_sel_keys = vec![one];
                        }
                        this.open_context_menu(
                            ContextMenuTarget::Keyframe {
                                layer_id: lid_rclick.clone(),
                                prop_path: path_rclick.clone(),
                                at_s: t,
                            },
                            pos,
                        );
                        cx.notify();
                    });
                })
                .child("◆"),
        );
    }

    // Row marquee overlay (fractions of the cached lane geometry).
    if let Some(mq) = tl_marquee {
        if mq.layer_id == layer_id && mq.path == prop_path {
            let (lane_x, lane_w) = tl_geom;
            let fx0 = ((mq.x0 - lane_x) / lane_w.max(1.0)).clamp(0.0, 1.0);
            let fx1 = ((mq.x1 - lane_x) / lane_w.max(1.0)).clamp(0.0, 1.0);
            let (a, b) = if fx0 <= fx1 { (fx0, fx1) } else { (fx1, fx0) };
            lane = lane.child(
                div()
                    .id(SharedString::from(format!(
                        "tl_lane_marquee_{}_{}",
                        layer_id,
                        prop_path.replace('.', "_")
                    )))
                    .test_support()
                    .absolute()
                    .top(px(2.))
                    .bottom(px(2.))
                    .left(relative(a))
                    .right(relative(1.0 - b))
                    .border_1()
                    .border_color(ae::amber())
                    .bg(Rgba {
                        r: 1.0,
                        g: 0.62,
                        b: 0.04,
                        a: 0.08,
                    }),
            );
        }
    }

    lane = lane.child(
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(1.))
            .bg(ae::accent_playhead())
            .left(relative(playhead_percent / 100.0)),
    );

    lane
}

struct TimelineScrubArgs<'a> {
    id: ElementId,
    label: &'static str,
    val_str: String,
    layer_id: String,
    value_key: String,
    drag_factor: f32,
    wheel_step: f32,
    state: &'a Entity<EditorState>,
    panel_entity: &'a Entity<TimelinePanel>,
    cx: &'a App,
}

fn timeline_scrub(args: TimelineScrubArgs<'_>) -> Div {
    let TimelineScrubArgs {
        id,
        label,
        val_str,
        layer_id,
        value_key,
        drag_factor,
        wheel_step,
        state,
        panel_entity,
        cx,
    } = args;
    let prop_path_static: &'static str = match value_key.as_str() {
        "anchor_x" => "transform.anchor_point.x",
        "anchor_y" => "transform.anchor_point.y",
        "pos_x" => "transform.position.x",
        "pos_y" => "transform.position.y",
        "scale_x" => "transform.scale.x",
        "scale_y" => "transform.scale.y",
        "rotation" => "transform.rotation",
        "pos_z" => "transform.position_z",
        "anchor_z" => "transform.anchor_z",
        "rot_x" => "transform.rotation_x",
        "rot_y" => "transform.rotation_y",
        "opacity" => "opacity",
        _ => "transform.position",
    };
    let canonical_path = crate::state::EditorState::canonical_modifier_path(value_key.as_str());
    let is_linked = state
        .read(cx)
        .is_layer_property_linked(&layer_id, &canonical_path);
    let has_modifier = state
        .read(cx)
        .get_layer_modifier_graph(&layer_id, &canonical_path)
        .is_some();
    let display_str = if is_linked || has_modifier {
        let v = state
            .read(cx)
            .get_layer_property_live_value(&layer_id, &canonical_path);
        match value_key.as_str() {
            "rotation" => format!("{:.1}°", v),
            "scale_x" | "scale_y" | "opacity" => format!("{:.0}%", v),
            _ => format!("{:.0}", v),
        }
    } else {
        val_str
    };

    // After Effects-style value pill: drag horizontally to scrub,
    // mouse-wheel for fine steps, click (no drag) for keyboard entry.
    // There are no +/- buttons anywhere on timeline values.
    let edit_key = format!("tl:{}:{}", layer_id, value_key);
    let edit_state = state.read(cx);
    let editor_opt = edit_state.value_editor.clone();
    let is_editing = !is_linked && edit_state.value_edit_key.as_deref() == Some(edit_key.as_str());
    let edit_id = id;
    let value_child: AnyElement =
        match (is_editing, editor_opt) {
            (true, Some(editor)) => div()
                .w_full()
                .on_action({
                    let st = state.clone();
                    move |_: &Escape, _window: &mut Window, cx: &mut App| {
                        st.update(cx, |s, cx| {
                            if s.end_value_edit_state() {
                                cx.notify();
                            }
                        });
                    }
                })
                .child(Input::new(&editor).id(edit_id.clone()).w_full())
                .into_any_element(),
            _ => {
                let panel_down = panel_entity.clone();
                let panel_rclick = panel_entity.clone();
                let state_wheel = state.clone();
                let state_fast = state.clone();
                let lid_down = layer_id.clone();
                let key_down = value_key.clone();
                let lid_rclick = layer_id.clone();
                let lid_wheel = layer_id.clone();
                let key_wheel = value_key.clone();

                let mut val_view = div()
                    .id(edit_id)
                    .test_support()
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .border_1()
                    .text_xs()
                    .font_medium();

                if is_linked {
                    val_view = val_view
                        .bg(ae::gunmetal())
                        .border_color(ae::danger())
                        .text_color(ae::danger())
                        .cursor_not_allowed();
                } else if has_modifier {
                    val_view = val_view
                        .bg(ae::tint())
                        .border_color(ae::haze())
                        .text_color(ae::silver())
                        .cursor_col_resize()
                        .hover(|s| s.bg(ae::tint_hover()));
                } else {
                    val_view = val_view
                        .bg(cx.theme().secondary)
                        .border_color(cx.theme().border)
                        .text_color(cx.theme().foreground)
                        .cursor_col_resize()
                        .hover(|s| {
                            s.bg(cx.theme().accent)
                                .text_color(cx.theme().accent_foreground)
                        });
                }

                if !is_linked {
                    val_view = val_view
                        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                            let curr_x = event.position.x / px(1.0);
                            panel_down.update(cx, |this, _| {
                                this.scrub_layer = Some(lid_down.clone());
                                this.scrub_key = Some(key_down.clone());
                                this.scrub_last_x = Some(curr_x);
                                this.scrub_moved = false;
                                this.scrub_factor = drag_factor;
                            });
                            // Scrubbing previews fast; release restores quality.
                            state_fast.update(cx, |s, cx| {
                                s.checkpoint();
                                s.preview_fast = true;
                                cx.notify();
                            });
                        })
                        .on_scroll_wheel(move |event, _window, cx| {
                            let dy = match event.delta {
                                ScrollDelta::Pixels(p) => p.y / px(1.0),
                                ScrollDelta::Lines(l) => l.y * 5.0,
                            };
                            if dy != 0.0 {
                                let step = if dy > 0.0 { wheel_step } else { -wheel_step };
                                let lid = lid_wheel.clone();
                                let key = key_wheel.clone();
                                state_wheel.update(cx, |s, cx| {
                                    // Discrete wheel step = one undoable nudge.
                                    s.checkpoint();
                                    s.nudge_timeline_value(&lid, &key, step);
                                    cx.notify();
                                });
                            }
                        });
                }

                val_view = val_view.on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                    let pos = event.position;
                    panel_rclick.update(cx, |this, cx| {
                        this.open_context_menu(
                            ContextMenuTarget::Property {
                                layer_id: lid_rclick.clone(),
                                prop_path: prop_path_static,
                            },
                            pos,
                        );
                        cx.notify();
                    });
                });

                if is_linked {
                    val_view
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .w(px(12.))
                                        .h(px(12.))
                                        .items_center()
                                        .justify_center()
                                        .text_color(ae::danger())
                                        .child(gpui_kit::assets::IconName::Link),
                                )
                                .child(display_str),
                        )
                        .into_any_element()
                } else if has_modifier {
                    let mg_lid = layer_id.clone();
                    let mg_path = canonical_path.clone();
                    let mg_state = state.clone();
                    let mg_lid_rm = mg_lid.clone();
                    let mg_path_rm = mg_path.clone();
                    let mg_state_rm = state.clone();
                    val_view
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .w(px(12.))
                                    .h(px(12.))
                                    .items_center()
                                    .justify_center()
                                    .text_color(ae::haze())
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.8))
                                    .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                        crate::modifier_graph_view::open_modifier_graph_window(
                                            mg_state.clone(),
                                            mg_lid.clone(),
                                            mg_path.clone(),
                                            window,
                                            cx,
                                        );
                                    })
                                    .on_mouse_down(MouseButton::Right, move |_event, _window, cx| {
                                        cx.stop_propagation();
                                        mg_state_rm.update(cx, |s, cx| {
                                            s.remove_layer_modifier_graph(&mg_lid_rm, &mg_path_rm);
                                            cx.notify();
                                        });
                                    })
                                    .child(gpui_kit::assets::IconName::Workflow),
                            )
                            .child(display_str),
                    )
                    .into_any_element()
                } else {
                    val_view.child(display_str).into_any_element()
                }
            }
        };

    h_flex()
        .gap_1()
        .items_center()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(value_child)
}

#[derive(Clone, Debug)]

pub enum ContextMenuTarget {
    Layer(String),
    Effect {
        layer_id: String,
        effect_id: String,
    },
    Property {
        layer_id: String,
        prop_path: &'static str,
    },
    Mask {
        layer_id: String,
        mask_id: String,
    },
    /// One keyframe (timeline diamond or graph point): interpolation,
    /// easing, and deletion act on this key only.
    Keyframe {
        layer_id: String,
        prop_path: String,
        at_s: f64,
    },
    EmptyTrackArea,
}

/// Live rename editor for one layer (Enter commits, blur cancels).
pub struct LayerRenameEditor {
    pub target: String,
    pub editor: Entity<InputState>,
    pub _sub: Subscription,
}

#[derive(Clone, Debug)]
pub struct ContextMenuState {
    pub target: ContextMenuTarget,
    /// Window-space cursor position (cursor-anchored menu).
    pub pos: Point<Pixels>,
}

/// Snapshot row for one timeline layer header.
type TimelineLayerRow = (
    String,
    BlendMode,
    TrackMatteMode,
    Option<String>,
    Vec<(String, String)>,
    Vec<(String, project::MaskMode)>,
);

pub struct TimelinePanel {
    pub easing_dropdown_open: bool,
    pub animation_dropdown_open: bool,
    /// Cached button origins (window px) so the dropdown popups open
    /// directly above their buttons.
    pub ease_btn_pos: Option<(f32, f32)>,
    pub anim_btn_pos: Option<(f32, f32)>,

    focus_handle: FocusHandle,
    state: Entity<EditorState>,
    _subscription: Subscription,
    expanded_layers: HashSet<String>,
    expanded_groups: HashSet<String>,
    /// Retained timeline-row Combobox states (key embeds the selected
    /// index — and parent candidates — so undo/renames/add-remove
    /// recreate state instead of showing stale picks; stale pruned).
    pub tl_combos: HashMap<String, Entity<ComboboxState<SearchableVec<String>>>>,
    pub tl_combo_subs: HashMap<String, Subscription>,
    /// Parent Combobox option fingerprints per layer (recreate on change).
    pub tl_parent_fp: HashMap<String, String>,
    pub context_menu: Option<ContextMenuState>,
    pub layer_rename: Option<LayerRenameEditor>,
    pub is_scrubbing_ruler: bool,
    pub last_scrub_frame: Option<i64>,
    pub ruler_origin_x: f32,
    pub ruler_width: f32,
    pub graph_plot_origin_x: f32,
    pub graph_plot_width: f32,
    pub graph_plot_origin_y: f32,
    pub graph_plot_height: f32,
    /// Drag state for layer strip interactions (After Effects-style)
    pub drag_action: Option<TimelineDragAction>,
    pub drag_last_x: f32,
    /// After Effects-style value scrub: which timeline row is being dragged.
    pub scrub_layer: Option<String>,
    pub scrub_key: Option<String>,
    pub scrub_last_x: Option<f32>,
    pub scrub_moved: bool,
    pub scrub_factor: f32,
    /// Active spline/graph keyframe drag (time + value).
    pub graph_drag: Option<GraphKeyDrag>,
    /// Selected spline/timeline keys (`layer_id`, `path`, key time, AE
    /// marquee style). The bottom-bar easing row acts on the last one.
    /// Set on key grab / marquee; sticky afterwards; Escape clears.
    pub graph_sel_keys: Vec<(String, String, f64)>,
    /// Cached lane origin/width (window px, silent prepaint).
    pub tl_lane_x: f32,
    pub tl_lane_w: f32,
    /// Active graph-plot marquee (window px + view snapshot at press).
    pub graph_marquee: Option<GraphMarquee>,
    /// Active timeline-lane marquee (single prop row, window px).
    pub tl_marquee: Option<TlMarquee>,
    /// Active tangent-handle drag (Bezier curve editing).
    pub graph_tan_drag: Option<GraphTangentDrag>,
    /// Graph Editor value axis (Value / Speed tabs).
    pub graph_tab: GraphTab,
    /// Isolate: plot only the focused series.
    pub graph_isolate: bool,
    /// Grid + keyframe diamond visibility (AE Grid / Keys toggles).
    pub graph_show_grid: bool,
    pub graph_show_keys: bool,
    /// Hidden series (`layer_id:path`) via the legend eye.
    pub graph_hidden: HashSet<String>,
    /// Graph editor property search query (filters the legend series).
    pub graph_search: String,
    /// Explicit graph viewport (None = auto-fit full range).
    pub graph_view: Option<GraphViewRect>,
    /// Timeline layer reorder drag: (layer id, from-index).
    pub reorder_drag: Option<(String, usize)>,
    /// Hovered row index as drop target while reordering.
    pub reorder_hover: Option<usize>,
    /// Window-y where the reorder press started (threshold gate).
    pub reorder_start_y: f32,
    /// Active timeline keyframe drag (interactive moving of keyframe along timeline).
    pub keyframe_drag: Option<TimelineKeyframeDrag>,
    /// Timeline zoom factor (1.0 = fit whole comp, 2.0 = 200%, etc.).
    pub timeline_zoom: f32,
    /// Timeline view window start time in seconds (for panning when zoomed in).
    pub timeline_view_t0: f64,
    /// Zoom-percentage scrub drag: press-x and zoom at press (None = idle).
    pub zoom_scrub: Option<(f32, f32)>,
    /// Whether the zoom scrub moved (distinguishes drag-scrub from click).
    pub zoom_scrub_moved: bool,
}

/// Active drag of a keyframe along the timeline time ruler.
#[derive(Clone, Debug)]
pub struct TimelineKeyframeDrag {
    pub layer_id: String,
    pub prop_path: String,
    pub original_time_s: f64,
    pub current_time_s: f64,
    pub initial_mouse_x: f32,
    pub moved: bool,
    /// Marquee companions: (layer, path, grab time, current time), moved
    /// by the same time delta as the leader.
    pub followers: Vec<(String, String, f64, f64)>,
}

/// Describes what kind of drag the user is performing on the timeline layer strip.
#[derive(Clone, Debug)]
pub enum TimelineDragAction {
    /// Dragging the body of a layer strip (slip/move both in+out)
    SlipLayer {
        layer_id: String,
        initial_mouse_x: f32,
        initial_in_frame: i64,
        initial_out_frame: i64,
    },
    /// Dragging the left trim handle (change in-point)
    TrimIn {
        layer_id: String,
        initial_mouse_x: f32,
        initial_in_frame: i64,
        initial_out_frame: i64,
    },
    /// Dragging the right trim handle (change out-point)
    TrimOut {
        layer_id: String,
        initial_mouse_x: f32,
        initial_in_frame: i64,
        initial_out_frame: i64,
    },
}

/// Active drag of a single spline/graph keyframe (After Effects Graph Editor).
#[derive(Clone, Debug)]
pub struct GraphKeyDrag {
    pub layer_id: String,
    pub path: String,
    /// Key time at drag start / last committed position (seconds).
    pub at_s: f64,
    pub last_x: f32,
    pub last_y: f32,
    pub v_min: f32,
    pub v_max: f32,
    pub duration: f64,
    /// Visible time span (seconds) for px→dt scaling (zoom-aware).
    pub span: f64,
    /// True once the pointer actually moved (a press without movement is a
    /// click: the mousedown checkpoint is undone so clicks leave no undo).
    pub moved: bool,
    /// Marquee companions: (layer, path, current time), moved by the same
    /// per-move delta as the leader.
    pub followers: Vec<(String, String, f64)>,
}

/// Graph-plot marquee in progress (plot fractions + the view rect the
/// press rendered with, so hit-testing matches what the user saw).
#[derive(Clone, Debug)]
pub struct GraphMarquee {
    pub fx0: f32,
    pub fy0: f32,
    pub fx1: f32,
    pub fy1: f32,
    pub view: GraphViewRect,
    /// Shift held at press: add to the selection instead of replacing.
    pub add: bool,
}

/// Timeline-lane marquee in progress (one prop row; y excursion clamped).
#[derive(Clone, Debug)]
pub struct TlMarquee {
    pub layer_id: String,
    pub path: String,
    pub t_start: f64,
    pub duration: f64,
    pub x0: f32,
    pub x1: f32,
    /// Shift held at press: add to the selection instead of replacing.
    pub add: bool,
}

/// Active drag of one graph tangent handle (Bezier curve editing).
#[derive(Clone, Debug)]
pub struct GraphTangentDrag {
    pub layer_id: String,
    pub path: String,
    pub at_s: f64,
    pub is_in: bool,
    pub hx: f32,
    pub hy: f32,
    pub seg_t: f64,
    pub seg_v: f32,
    pub last_x: f32,
    pub last_y: f32,
    pub span: f64,
    pub vspan: f32,
    pub moved: bool,
}

/// Graph Editor value axis mode (AE Value Graph / Speed Graph tabs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GraphTab {
    #[default]
    Value,
    Speed,
}

/// Render snapshot of the TimelinePanel's graph chrome (the panel itself
/// is already borrowed by render, so values cross by clone).
#[derive(Clone)]
pub struct GraphUi {
    pub tab: GraphTab,
    pub isolate: bool,
    pub show_grid: bool,
    pub show_keys: bool,
    pub hidden: HashSet<String>,
    pub view: Option<GraphViewRect>,
    pub drag: Option<GraphKeyDrag>,
    /// Selected spline keys for the bottom-bar easing row (acts on the
    /// last). Threaded through (not read off the panel entity) because
    /// render may not re-enter its own entity.
    pub sel_keys: Vec<(String, String, f64)>,
    /// Active plot marquee (fractions + view snapshot) for the overlay.
    pub marquee: Option<GraphMarquee>,
    /// Property search query for the legend.
    pub search: String,
}

/// Popup origin (top-left, window px) for a fixed 200x400 dropdown
/// opening directly above its bottom-bar button.
pub(crate) fn dropdown_above(win_w: f32, btn: Option<(f32, f32)>) -> (f32, f32) {
    let (bx, by) = btn.unwrap_or((win_w - 216.0, 480.0));
    (bx.min(win_w - 216.0).max(8.0), (by - 408.0).max(8.0))
}

/// Resolved spline selection for the easing bar: (label, path, interp,
// in-tangent, out-tangent, key time).
type SelEaseKey = (
    String,
    String,
    project::KeyframeInterpolation,
    Option<(f32, f32)>,
    Option<(f32, f32)>,
    f64,
);

/// Explicit graph viewport (AE Fit View / Fit Sel). `None` = auto-fit the
/// full composition range + padded value range.
#[derive(Clone, Copy, Debug)]
pub struct GraphViewRect {
    pub t0: f64,
    pub t1: f64,
    pub v0: f32,
    pub v1: f32,
}

/// Graph legend series row as a value-like component (guide:
/// RenderOnce when all inputs come from the caller and no state is
/// retained between frames). Eye, focus, live value and key toggle.
#[derive(IntoElement)]
struct GraphLegendRow {
    state: Entity<EditorState>,
    panel: Entity<TimelinePanel>,
    layer_id: String,
    path: String,
    label: String,
    color: Rgba,
    value_text: String,
    veiled: bool,
    focused: bool,
    key_here: bool,
}

impl RenderOnce for GraphLegendRow {
    fn render(self, _: &mut Window, _cx: &mut App) -> impl IntoElement {
        let s_focus = self.state.clone();
        let s_key = self.state.clone();
        let p_eye = self.panel.clone();
        let path_c = self.path.clone();
        let path_k = self.path.clone();
        let lid_k = self.layer_id.clone();
        let eye_key = format!("{}:{}", self.layer_id, self.path);
        h_flex()
            .id(SharedString::from(format!(
                "graph_legend_row_{}_{}",
                self.layer_id, self.path
            )))
            .test_support()
            .pl_5()
            .pr_1()
            .py_0p5()
            .gap_1p5()
            .items_center()
            .rounded_sm()
            .bg(if self.focused {
                ae::control()
            } else {
                ae::transparent()
            })
            .child(
                div()
                    .cursor_pointer()
                    .text_color(if self.veiled { ae::dim() } else { ae::text() })
                    .text_xs()
                    .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                        p_eye.update(cx, |this, cx| {
                            this.toggle_graph_series(&eye_key);
                            cx.notify();
                        });
                    })
                    .child(if self.veiled { "○" } else { "◉" }),
            )
            .child(div().w(px(8.)).h(px(2.)).rounded_sm().bg(self.color))
            .child(
                div()
                    .cursor_pointer()
                    .flex_1()
                    .truncate()
                    .text_xs()
                    .text_color(if self.veiled { ae::dim() } else { ae::text() })
                    .hover(|s| s.text_color(ae::white()))
                    .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                        let p = path_c.clone();
                        s_focus.update(cx, |s, cx| {
                            s.set_spline_prop_path(&p);
                            cx.notify();
                        });
                    })
                    .child(self.label),
            )
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(self.color)
                    .child(self.value_text),
            )
            .child(
                div()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(if self.key_here {
                        ae::amber()
                    } else {
                        ae::dim()
                    })
                    .hover(|s| s.text_color(ae::white()))
                    .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                        s_key.update(cx, |s, cx| {
                            s.toggle_layer_keyframe_at_current_time(&lid_k, &path_k);
                            cx.notify();
                        });
                    })
                    .child(if self.key_here { "◆" } else { "◇" }),
            )
    }
}

/// Display unit for a graph path (AE value readouts).
fn graph_unit(path: &str) -> &'static str {
    let base = match path.rsplit_once('.') {
        Some((b, c)) if c == "x" || c == "y" => b,
        _ => path,
    };
    match base {
        "transform.anchor_point"
        | "transform.position"
        | "transform.position_z"
        | "transform.anchor_z" => "px",
        "transform.scale" | "opacity" => "%",
        "transform.rotation" | "transform.rotation_x" | "transform.rotation_y" => "°",
        "text.font_size"
        | "shape.rect_width"
        | "shape.rect_height"
        | "shape.corner_radius"
        | "shape.ellipse_rx"
        | "shape.ellipse_ry"
        | "shape.dash"
        | "shape.dash_gap"
        | "shape.dash_offset" => "px",
        _ => "",
    }
}

/// Graph Editor plot height (shared by layout, tooltip, and drag math).
const GRAPH_PLOT_H: f32 = 180.0;

/// Resolve a finished graph marquee to key refs: visible series only
/// (legend eye + isolate + focus respected). Time is always boxed; value
/// is boxed on the Value tab and ignored on the Speed tab (speeds live in
/// a different unit space than the box).
fn marquee_pick_graph_keys(
    series: &[GraphSeries],
    layer_id: &str,
    hidden: &HashSet<String>,
    isolate: bool,
    focus_path: &str,
    speed_tab: bool,
    mq: &GraphMarquee,
) -> Vec<(String, String, f64)> {
    let is_focused = |path: &str| -> bool {
        path == focus_path
            || (!focus_path.is_empty()
                && !focus_path.ends_with(".x")
                && !focus_path.ends_with(".y")
                && (path == format!("{focus_path}.x") || path == format!("{focus_path}.y")))
    };
    let (fx_lo, fx_hi) = if mq.fx0 <= mq.fx1 {
        (mq.fx0, mq.fx1)
    } else {
        (mq.fx1, mq.fx0)
    };
    let (fy_lo, fy_hi) = if mq.fy0 <= mq.fy1 {
        (mq.fy0, mq.fy1)
    } else {
        (mq.fy1, mq.fy0)
    };
    let tspan = (mq.view.t1 - mq.view.t0).max(1e-5);
    let vspan = (mq.view.v1 - mq.view.v0).max(1e-5);
    let mut out = Vec::new();
    for se in series {
        if hidden.contains(&format!("{layer_id}:{}", se.path)) {
            continue;
        }
        if isolate && !is_focused(&se.path) {
            continue;
        }
        for k in &se.keys {
            let fx = ((k.t - mq.view.t0) / tspan) as f32;
            if fx < fx_lo - 1e-6 || fx > fx_hi + 1e-6 {
                continue;
            }
            if !speed_tab {
                let fy = 1.0 - (k.v - mq.view.v0) / vspan;
                if fy < fy_lo - 1e-6 || fy > fy_hi + 1e-6 {
                    continue;
                }
            }
            out.push((layer_id.to_string(), se.path.clone(), k.t));
        }
    }
    out
}

/// Live value of the graph key nearest `at_s` (leader + multi-drag
/// followers share this lookup).
fn graph_key_live_value(s: &EditorState, layer_id: &str, path: &str, at_s: f64) -> Option<f32> {
    s.graph_series(layer_id)
        .iter()
        .find(|se| se.path == path)
        .and_then(|se| {
            se.keys
                .iter()
                .min_by(|a, b| {
                    (a.t - at_s)
                        .abs()
                        .partial_cmp(&(b.t - at_s).abs())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|k| k.v)
        })
}
pub(crate) fn draw_point_cap(
    path: &mut gpui::Path<gpui::Pixels>,
    p: gpui::Point<gpui::Pixels>,
    radius: f32,
) {
    let r = gpui::px(radius);
    let p_top = gpui::point(p.x, p.y - r);
    let p_bot = gpui::point(p.x, p.y + r);
    let p_left = gpui::point(p.x - r, p.y);
    let p_right = gpui::point(p.x + r, p.y);
    let st = (
        gpui::point(0., 1.),
        gpui::point(0., 1.),
        gpui::point(0., 1.),
    );
    path.push_triangle((p_top, p_left, p_bot), st);
    path.push_triangle((p_top, p_bot, p_right), st);
}

pub(crate) fn draw_line_segment(
    path: &mut gpui::Path<gpui::Pixels>,
    p0: gpui::Point<gpui::Pixels>,
    p1: gpui::Point<gpui::Pixels>,
    thickness: f32,
) {
    let dx = (p1.x - p0.x) / gpui::px(1.0);
    let dy = (p1.y - p0.y) / gpui::px(1.0);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.001 {
        return;
    }
    let half = thickness * 0.5;
    let nx = -dy / len * half;
    let ny = dx / len * half;
    let v0 = gpui::point(p0.x + gpui::px(nx), p0.y + gpui::px(ny));
    let v1 = gpui::point(p0.x - gpui::px(nx), p0.y - gpui::px(ny));
    let v2 = gpui::point(p1.x - gpui::px(nx), p1.y - gpui::px(ny));
    let v3 = gpui::point(p1.x + gpui::px(nx), p1.y + gpui::px(ny));

    let st = (
        gpui::point(0., 1.),
        gpui::point(0., 1.),
        gpui::point(0., 1.),
    );
    path.push_triangle((v0, v1, v2), st);
    path.push_triangle((v0, v2, v3), st);
    draw_point_cap(path, p0, half);
    draw_point_cap(path, p1, half);
}

#[derive(Clone)]
struct GraphCurveData {
    color: Rgba,
    dimmed: bool,
    points: Vec<(f32, f32)>,
}

#[derive(Clone)]
struct GraphHandleData {
    color: Rgba,
    kx: f32,
    ky: f32,
    hx: f32,
    hy: f32,
}

#[derive(Clone)]
pub(crate) struct OverlayCurve {
    pub(crate) points: Vec<gpui::Point<gpui::Pixels>>,
    pub(crate) color: Rgba,
    pub(crate) thickness: f32,
}

#[derive(Clone)]
pub(crate) struct OverlayLeader {
    pub(crate) p0: gpui::Point<gpui::Pixels>,
    pub(crate) p1: gpui::Point<gpui::Pixels>,
    pub(crate) color: Rgba,
    pub(crate) thickness: f32,
}

struct GraphHandleDescriptor {
    is_in: bool,
    hx: f32,
    hy: f32,
    start_t: f64,
    start_v: f32,
    seg_t: f64,
    seg_v: f32,
}

///
/// Shows one normalized curve per animated scalar property of the selected
/// layer (`graph_series`), sampled via `evaluate_graph_param`. Keyframes are
/// draggable diamonds (time = x, value = y); right-click cycles
/// Linear -> Bezier -> Hold. Background slices seek the playhead.
fn render_graph_view(
    state: &Entity<EditorState>,
    panel_entity: &Entity<TimelinePanel>,
    selected_layer_id: Option<String>,
    gui: &GraphUi,
    search_input: &Entity<InputState>,
    cx: &App,
) -> AnyElement {
    let (comp_duration, current_time, fps, spline_prop) = {
        let s = state.read(cx);
        let comp = s.active_composition();
        (
            comp.map(|c| c.duration_seconds()).unwrap_or(5.0),
            s.clock.position_seconds(),
            comp.map(|c| c.frame_rate).unwrap_or(30.0),
            s.spline_prop_path.clone(),
        )
    };
    let duration = comp_duration.max(0.01);

    // Panel chrome state (tabs, isolate, grid/keys, hidden series, view).
    let tab = gui.tab;
    let isolate = gui.isolate;
    let show_grid = gui.show_grid;
    let show_keys = gui.show_keys;
    let hidden = gui.hidden.clone();
    let view_opt = gui.view;
    let gdrag = gui.drag.clone();
    let search = gui.search.clone();

    // Header legend data: focused-series matching (exact path, or the
    // `.x`/`.y` pair when focus names a Vec2 base like
    // `transform.position`).
    let lid_opt = selected_layer_id.clone();
    let series: Vec<GraphSeries> = match &lid_opt {
        Some(lid) => state.read(cx).graph_series(lid),
        None => Vec::new(),
    };
    let is_focused = |path: &str| -> bool {
        path == spline_prop
            || (!spline_prop.is_empty()
                && !spline_prop.ends_with(".x")
                && !spline_prop.ends_with(".y")
                && (path == format!("{spline_prop}.x") || path == format!("{spline_prop}.y")))
    };
    let series_key = |lid: &str, path: &str| format!("{lid}:{path}");
    let is_visible = |lid: &str, path: &str| -> bool {
        !hidden.contains(&series_key(lid, path)) && (!isolate || is_focused(path))
    };
    let visible_idx: Vec<usize> = series
        .iter()
        .enumerate()
        .filter(|(_, se)| {
            lid_opt
                .as_deref()
                .map(|lid| is_visible(lid, &se.path))
                .unwrap_or(false)
        })
        .map(|(i, _)| i)
        .collect();
    let focus_idx: Option<usize> = visible_idx
        .iter()
        .find(|&&i| is_focused(&series[i].path))
        .copied()
        .or(visible_idx.first().copied());

    // Readouts for the focused series at the playhead.
    let (focus_label, focus_unit, focus_val, focus_speed) = {
        let s = state.read(cx);
        match (lid_opt.as_deref(), focus_idx) {
            (Some(lid), Some(i)) => {
                let se = &series[i];
                let v = s
                    .evaluate_graph_param(lid, &se.path, current_time)
                    .unwrap_or(0.0);
                let h = (0.5 / fps.max(1.0)).max(1e-4);
                let v0 = s
                    .evaluate_graph_param(lid, &se.path, (current_time - h).max(0.0))
                    .unwrap_or(v);
                let v1 = s
                    .evaluate_graph_param(lid, &se.path, (current_time + h).min(duration))
                    .unwrap_or(v);
                let dt = ((current_time + h).min(duration) - (current_time - h).max(0.0)).max(1e-6);
                (
                    se.label.clone(),
                    graph_unit(&se.path).to_string(),
                    v,
                    ((v1 - v0) as f64 / dt).abs() as f32,
                )
            }
            _ => ("—".to_string(), String::new(), 0.0, 0.0),
        }
    };

    // --- AE header bar: legend count, isolate, tabs, fit, readout, grid ---
    let p_iso = panel_entity.clone();
    let p_tab_v = panel_entity.clone();
    let p_tab_s = panel_entity.clone();
    let p_fit = panel_entity.clone();
    let p_fitsel = panel_entity.clone();
    let p_grid = panel_entity.clone();
    let p_keys = panel_entity.clone();
    let s_fitsel = state.clone();
    let lid_fitsel = lid_opt.clone();
    let focus_fitsel = spline_prop.clone();
    let tab_btn = |id: &'static str, label: &str, on: bool| {
        div()
            .id(id)
            .test_support()
            .cursor_pointer()
            .px_2()
            .py_0p5()
            .rounded_sm()
            .bg(if on { ae::accent() } else { ae::control() })
            .text_color(if on { ae::on_accent() } else { ae::text() })
            .hover(|s| s.bg(ae::hover()))
            .text_xs()
            .child(label.to_string())
    };
    // Compact toolbar row (AE graph bar): tabs, fit, readout, grid/keys.
    // Wraps rather than clipping controls when the dock is narrow.
    let header = h_flex()
        .px_2()
        .py_1()
        .gap_2()
        .flex_wrap()
        .items_center()
        .border_b_1()
        .border_color(ae::border())
        .bg(ae::panel())
        .text_xs()
        .child(
            div()
                .id("graph_isolate_toggle")
                .test_support()
                .cursor_pointer()
                .px_2()
                .py_0p5()
                .rounded_sm()
                .bg(if isolate { ae::accent() } else { ae::control() })
                .text_color(if isolate { ae::on_accent() } else { ae::text() })
                .hover(|s| s.bg(ae::hover()))
                .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                    p_iso.update(cx, |this, cx| {
                        this.graph_isolate = !this.graph_isolate;
                        cx.notify();
                    });
                })
                .child(if isolate { "Isolate" } else { "Animated" }),
        )
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .child(
                    tab_btn("graph_tab_value", "Value Graph", tab == GraphTab::Value)
                        .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                            p_tab_v.update(cx, |this, cx| {
                                this.graph_tab = GraphTab::Value;
                                cx.notify();
                            });
                        }),
                )
                .child(
                    tab_btn("graph_tab_speed", "Speed Graph", tab == GraphTab::Speed)
                        .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                            p_tab_s.update(cx, |this, cx| {
                                this.graph_tab = GraphTab::Speed;
                                cx.notify();
                            });
                        }),
                ),
        )
        .child(
            div()
                .id("graph_fit_view")
                .test_support()
                .cursor_pointer()
                .px_2()
                .py_0p5()
                .rounded_sm()
                .bg(ae::control())
                .text_color(ae::text())
                .hover(|s| s.bg(ae::hover()))
                .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                    p_fit.update(cx, |this, cx| {
                        this.reset_graph_view();
                        cx.notify();
                    });
                })
                .child("Fit View [F]"),
        )
        .child(
            div()
                .id("graph_fit_sel")
                .test_support()
                .cursor_pointer()
                .px_2()
                .py_0p5()
                .rounded_sm()
                .bg(ae::control())
                .text_color(ae::text())
                .hover(|s| s.bg(ae::hover()))
                .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                    // Fit Sel: frame the focused series' keys (AE parity).
                    let rect = s_fitsel.read(cx).graph_series(&lid_fitsel.clone().unwrap_or_default())
                        .into_iter()
                        .filter(|se| {
                            focus_fitsel.is_empty()
                                || se.path == focus_fitsel
                                || se.path == format!("{}.x", focus_fitsel)
                                || se.path == format!("{}.y", focus_fitsel)
                        })
                        .flat_map(|se| se.keys.into_iter().map(|k| (k.t as f32, k.v)))
                        .fold(None::<(f32, f32, f32, f32)>, |acc, (t, v)| {
                            Some(match acc {
                                None => (t, t, v, v),
                                Some((a, b, c, d)) => (a.min(t), b.max(t), c.min(v), d.max(v)),
                            })
                        })
                        .map(|(a, b, c, d)| {
                            let tp = ((b - a) * 0.1).max(0.25);
                            let vp = ((d - c) * 0.15).max(0.5);
                            GraphViewRect { t0: (a - tp).max(0.0) as f64, t1: (b + tp) as f64, v0: c - vp, v1: d + vp }
                        });
                    p_fitsel.update(cx, |this, cx| {
                        this.graph_view = rect;
                        cx.notify();
                    });
                })
                .child("Fit Sel"),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .items_center()
                .child(div().text_color(ae::dim()).child("X:"))
                .child(
                    div()
                        .id("graph_readout")
                        .test_support()
                        .font_medium()
                        .truncate()
                        .text_color(ae::timecode())
                        .child(format!("{focus_label}  Value: {focus_val:.1} {focus_unit}  Speed: {focus_speed:.1} {focus_unit}/s")),
                ),
        )
        .child(
            div()
                .id("graph_toggle_grid")
                .test_support()
                .cursor_pointer()
                .px_2()
                .py_0p5()
                .rounded_sm()
                .bg(if show_grid { ae::accent() } else { ae::control() })
                .text_color(if show_grid { ae::on_accent() } else { ae::text() })
                .hover(|s| s.bg(ae::hover()))
                .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                    p_grid.update(cx, |this, cx| {
                        this.graph_show_grid = !this.graph_show_grid;
                        cx.notify();
                    });
                })
                .child("Grid"),
        )
        .child(
            div()
                .id("graph_toggle_keys")
                .test_support()
                .cursor_pointer()
                .px_2()
                .py_0p5()
                .rounded_sm()
                .bg(if show_keys { ae::accent() } else { ae::control() })
                .text_color(if show_keys { ae::on_accent() } else { ae::text() })
                .hover(|s| s.bg(ae::hover()))
                .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                    p_keys.update(cx, |this, cx| {
                        this.graph_show_keys = !this.graph_show_keys;
                        cx.notify();
                    });
                })
                .child("Keys"),
        );

    // Easing preset buttons. Origin is cached so the dropdown
    // popup opens directly above it (not at a fixed window corner).
    let p_ease_btn = panel_entity.clone();
    let easing_row = h_flex().gap_1().items_center().child(
        div()
            .cursor_pointer()
            .px_2()
            .py_0p5()
            .rounded_sm()
            .bg(ae::control())
            .hover(|s| s.bg(ae::hover()))
            .text_color(ae::text())
            .text_xs()
            .on_prepaint(move |bounds, _window, cx| {
                let ox = bounds.origin.x / px(1.0);
                let oy = bounds.origin.y / px(1.0);
                p_ease_btn.update(cx, |this, _cx| {
                    this.ease_btn_pos = Some((ox, oy));
                });
            })
            .on_mouse_down(MouseButton::Left, {
                let panel = panel_entity.clone();
                move |_e, _w, cx| {
                    panel.update(cx, |p, cx| {
                        p.easing_dropdown_open = !p.easing_dropdown_open;
                        p.animation_dropdown_open = false;
                        cx.notify();
                    });
                }
            })
            .child("Easing ▾"),
    );

    // --- Legend column: per-series eye, value, key for the SELECTED layer
    // (AE Graphed Properties pane). Other layers' curves stay out of the
    // way; select a layer to graph it.
    let legend = {
        let s = state.read(cx);
        let half_frame = 0.5 / fps.max(1.0);
        let layers: Vec<(String, String, bool)> = match s.active_composition() {
            Some(comp) => comp
                .layers
                .iter()
                .filter(|l| Some(&l.id) == lid_opt.as_ref())
                .map(|l| (l.id.clone(), l.name.clone(), true))
                .collect(),
            None => Vec::new(),
        };
        let query = search.trim().to_lowercase();
        let searching = !query.is_empty();
        let mut col = v_flex()
            .id("graph_legend")
            .test_support()
            .flex_none()
            .w_full()
            .gap_1()
            .py_1()
            .px_2()
            .child(
                div()
                    .id("graph_search_box")
                    .test_support()
                    .pb_1()
                    .child(Input::new(search_input)),
            );
        for (llid, lname, is_sel) in layers {
            let lseries: Vec<GraphSeries> = s
                .graph_series(&llid)
                .into_iter()
                .filter(|se| {
                    !searching
                        || se.label.to_lowercase().contains(&query)
                        || se.path.to_lowercase().contains(&query)
                })
                .collect();
            if lseries.is_empty() && !is_sel {
                continue;
            }
            let mut block = v_flex().gap_0p5().py_1();
            block = block.child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .text_xs()
                    .font_semibold()
                    .text_color(if is_sel { ae::text() } else { ae::dim() })
                    .child(div().child("▾"))
                    .child(div().truncate().child(lname)),
            );
            if lseries.is_empty() {
                block = block.child(div().pl_5().text_xs().text_color(ae::dim()).child(
                    if searching {
                        "No matching properties"
                    } else {
                        "No Curves"
                    },
                ));
            }
            for se in &lseries {
                let key = series_key(&llid, &se.path);
                let veiled = hidden.contains(&key);
                let focused_here = is_sel && is_focused(&se.path);
                let v_now = s
                    .evaluate_graph_param(&llid, &se.path, current_time)
                    .unwrap_or(0.0);
                let unit = graph_unit(&se.path);
                let kf_here = se
                    .keys
                    .iter()
                    .any(|k| (k.t - current_time).abs() <= half_frame);
                let scol = Rgba {
                    r: se.color.0,
                    g: se.color.1,
                    b: se.color.2,
                    a: 1.0,
                };
                block = block.child(GraphLegendRow {
                    state: state.clone(),
                    panel: panel_entity.clone(),
                    layer_id: llid.clone(),
                    path: se.path.clone(),
                    label: se.label.clone(),
                    color: scol,
                    value_text: format!("{v_now:.1} {unit}"),
                    veiled,
                    focused: focused_here,
                    key_here: kf_here,
                });
            }
            col = col.child(block);
        }
        col.into_any_element()
    };

    // Empty states.
    if lid_opt.is_none() {
        return v_flex()
            .flex_1()
            .gap_0()
            .child(header)
            .child(
                div()
                    .p_3()
                    .text_sm()
                    .text_color(ae::dim())
                    .child("Select a layer to edit its splines."),
            )
            .into_any_element();
    }
    if series.is_empty() {
        let s_add = state.clone();
        let lid_add = lid_opt.clone().unwrap_or_default();
        let focus_add = spline_prop.clone();
        return v_flex()
            .flex_1()
            .gap_0()
            .child(header)
            .child(
                h_flex()
                    .p_3()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .text_sm()
                            .text_color(ae::dim())
                            .child("No keys yet on this layer."),
                    )
                    .child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .bg(ae::accent())
                            .text_color(ae::on_accent())
                            .text_xs()
                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                let lid = lid_add.clone();
                                let prop = if focus_add.is_empty() {
                                    "opacity".to_string()
                                } else {
                                    focus_add.clone()
                                };
                                s_add.update(cx, |s, cx| {
                                    s.toggle_layer_keyframe_at_current_time(&lid, &prop);
                                    cx.notify();
                                });
                            })
                            .child("◆ Add key at playhead"),
                    ),
            )
            .into_any_element();
    }

    // View rect: stored (Fit Sel) or auto-fit full range + padded values.
    // Range follows the focused series (first visible fallback), so value
    // changes always fill the plot: sharing one range across differently
    // scaled props (opacity 0-100 vs rotation 0-360) would flatten the
    // small ones into a centered line. Axis + Fit Sel already follow focus.
    let range_idx: Vec<usize> = match focus_idx {
        Some(i) => vec![i],
        None => visible_idx.clone(),
    };
    const SAMPLES: usize = 240;
    // Sampled values per visible series, across the FULL duration (view
    // mapping applied at draw time so Fit Sel never resamples).
    let mut values_per_series: Vec<Vec<f32>> = Vec::new();
    {
        let s = state.read(cx);
        let lid = lid_opt.as_deref().unwrap_or("");
        for &si in &visible_idx {
            let se = &series[si];
            let mut vals = Vec::with_capacity(SAMPLES);
            for i in 0..SAMPLES {
                let t = i as f64 / (SAMPLES - 1) as f64 * duration;
                vals.push(s.evaluate_graph_param(lid, &se.path, t).unwrap_or(0.0));
            }
            values_per_series.push(vals);
        }
    }
    // Auto value range from the range series (samples + key values).
    let (mut a_min, mut a_max) = (f32::MAX, f32::MIN);
    for &si in &range_idx {
        if let Some(pos) = visible_idx.iter().position(|&i| i == si) {
            for &v in &values_per_series[pos] {
                a_min = a_min.min(v);
                a_max = a_max.max(v);
            }
        }
        for k in &series[si].keys {
            a_min = a_min.min(k.v);
            a_max = a_max.max(k.v);
        }
    }
    if a_min >= a_max {
        a_min -= 1.0;
        a_max += 1.0;
    }
    let vpad = ((a_max - a_min) * 0.12).max(0.001);
    let auto_view = GraphViewRect {
        t0: 0.0,
        t1: duration,
        v0: a_min - vpad,
        v1: a_max + vpad,
    };
    let view = view_opt.unwrap_or(auto_view);
    let tspan = (view.t1 - view.t0).max(1e-5);
    let vspan = (view.v1 - view.v0).max(1e-5);
    let x_of = |t: f64| -> f32 { ((t - view.t0) / tspan).clamp(0.0, 1.0) as f32 };
    let y_of = |v: f32| -> f32 { ((v - view.v0) / vspan).clamp(0.0, 1.0) };
    // Speed curves (units/s, central differences over the same samples).
    let speed_per_series: Vec<Vec<f32>> = values_per_series
        .iter()
        .map(|vals| {
            let dt = duration / (SAMPLES - 1) as f64;
            (0..SAMPLES)
                .map(|i| {
                    let (a, b) = if i == 0 {
                        (vals[0], vals[1])
                    } else if i + 1 == SAMPLES {
                        (vals[SAMPLES - 2], vals[SAMPLES - 1])
                    } else {
                        (vals[i - 1], vals[i + 1])
                    };
                    let steps = if i == 0 || i + 1 == SAMPLES { 1.0 } else { 2.0 };
                    ((b - a) as f64 / (dt * steps)).abs() as f32
                })
                .collect()
        })
        .collect();
    // Speed range for the Speed tab (shared across visible series).
    let (s_min, s_max) = {
        let (mut a, mut b) = (f32::MAX, f32::MIN);
        for vals in &speed_per_series {
            for &v in vals {
                a = a.min(v);
                b = b.max(v);
            }
        }
        if a >= b {
            a -= 1.0;
            b += 1.0;
        }
        let p = ((b - a) * 0.12).max(0.001);
        (a - p, b + p)
    };
    let sspan = (s_max - s_min).max(1e-5);
    let sy_of = |v: f32| -> f32 { ((v - s_min) / sspan).clamp(0.0, 1.0) };

    let playhead_x = x_of(current_time);
    let lid_graph = lid_opt.clone().unwrap_or_default();
    let half_frame2 = 0.5 / fps.max(1.0);

    // Speed of one series at one time (central difference, units/s).
    let series_speed_at = |lid: &str, path: &str, t: f64| -> f32 {
        let s = state.read(cx);
        let h = half_frame2.max(1e-4);
        let v0 = s
            .evaluate_graph_param(lid, path, (t - h).max(0.0))
            .unwrap_or(0.0);
        let v1 = s
            .evaluate_graph_param(lid, path, (t + h).min(duration))
            .unwrap_or(v0);
        let dt = ((t + h).min(duration) - (t - h).max(0.0)).max(1e-6);
        ((v1 - v0) as f64 / dt).abs() as f32
    };

    // Tooltip anchor: dragged key wins, else the focused series' key at
    // the playhead (AE pins the readout to the selected key).
    let tooltip: Option<(String, String, f32, f32, f32)> = {
        let pick = |lid: &str, path: &str, t: f64| -> Option<(String, String, f32, f32, f32)> {
            let se = series.iter().find(|se| se.path == path)?;
            let k = se.keys.iter().min_by(|a, b| {
                (a.t - t)
                    .abs()
                    .partial_cmp(&(b.t - t).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })?;
            let unit = graph_unit(path);
            let tc = TimeCode::from_seconds(k.t.max(0.0), fps);
            let spd = series_speed_at(lid, path, k.t);
            Some((
                format!("{}: {:.1} {unit} @ {tc}", se.label, k.v),
                format!("Speed: {spd:.1} {unit}/s"),
                x_of(k.t),
                y_of(k.v),
                spd,
            ))
        };
        if let Some(gd) = gdrag.clone() {
            pick(&gd.layer_id, &gd.path, gd.at_s)
        } else if let (Some(lid), Some(i)) = (lid_opt.as_deref(), focus_idx) {
            let se = &series[i];
            if se
                .keys
                .iter()
                .any(|k| (k.t - current_time).abs() <= half_frame2)
            {
                pick(lid, &se.path, current_time)
            } else {
                None
            }
        } else {
            None
        }
    };

    // Bottom-bar key position for the focused series.
    let key_info: String = match (lid_opt.as_deref(), focus_idx) {
        (Some(_), Some(i)) => {
            let se = &series[i];
            if se.keys.is_empty() {
                String::new()
            } else {
                let n = se
                    .keys
                    .iter()
                    .filter(|k| k.t <= current_time + half_frame2)
                    .count()
                    .max(1);
                let interp = se
                    .keys
                    .iter()
                    .min_by(|a, b| {
                        (a.t - current_time)
                            .abs()
                            .partial_cmp(&(b.t - current_time).abs())
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|k| match k.interp {
                        project::KeyframeInterpolation::Linear => "Linear",
                        project::KeyframeInterpolation::Bezier => "Bezier",
                        project::KeyframeInterpolation::Hold => "Hold",
                    })
                    .unwrap_or("");
                format!("Keyframe {n} of {} · {interp}", se.keys.len())
            }
        }
        _ => String::new(),
    };

    // Compact per-key easing (AE key interp row): the grabbed key, else
    // the focused key at the playhead, gets Linear / Ease In / Ease Out /
    // Hold buttons that act on that key only. No selection: key readout.
    let sel_ease_bar: AnyElement = {
        let stored = gui.sel_keys.last().cloned();
        let at_playhead = || -> Option<SelEaseKey> {
            let i = focus_idx?;
            if lid_graph.is_empty() {
                return None;
            }
            let se = &series[i];
            let k = se
                .keys
                .iter()
                .find(|k| (k.t - current_time).abs() <= half_frame2)?;
            Some((
                se.label.clone(),
                se.path.clone(),
                k.interp,
                k.in_tan,
                k.out_tan,
                k.t,
            ))
        };
        let resolved = match stored {
            Some((lid, path, at_s)) if lid == lid_graph => series
                .iter()
                .find(|se| se.path == path)
                .and_then(|se| {
                    se.keys
                        .iter()
                        .find(|k| (k.t - at_s).abs() <= half_frame2)
                        .map(|k| {
                            (
                                se.label.clone(),
                                path.clone(),
                                k.interp,
                                k.in_tan,
                                k.out_tan,
                                k.t,
                            )
                        })
                })
                .or_else(at_playhead),
            _ => at_playhead(),
        };
        match resolved {
            Some((label, path, interp, in_tan, out_tan, at_s)) => {
                use project::KeyframeInterpolation::{Bezier, Hold, Linear};
                let is_active = |ease: KeyEase| match (ease, interp) {
                    (KeyEase::Linear, Linear) | (KeyEase::Hold, Hold) => true,
                    (KeyEase::EaseIn, Bezier) => {
                        out_tan == Some((0.42, 0.0)) && in_tan == Some((1.0, 1.0))
                    }
                    (KeyEase::EaseOut, Bezier) => {
                        out_tan == Some((0.0, 0.0)) && in_tan == Some((0.58, 1.0))
                    }
                    _ => false,
                };
                let path_tag = path.replace(['.', ':'], "_");
                let ms = (at_s * 1000.0).round() as i64;
                // Manual value entry for the selected key: click the value
                // pill (After Effects-style) to type a number. Supports the
                // shared expression grammar ("+=", "1920/2"... committed via
                // gk: relative arithmetic) and dismisses on Enter/blur/Esc.
                let edit_key = format!("gk:{lid_graph}:{path}:{ms}");
                let live_val = state
                    .read(cx)
                    .graph_key_current_value(&lid_graph, &path, at_s);
                let val_text = live_val.map(|v| format!("{:.2}{}", v, graph_unit(&path)));
                let editing_here = {
                    let ed = state.read(cx);
                    ed.value_edit_key.as_deref() == Some(edit_key.as_str())
                        && ed.value_editor.is_some()
                };
                let editor_opt = state.read(cx).value_editor.clone();
                let value_child: AnyElement = match (editing_here, editor_opt) {
                    (true, Some(editor)) => div()
                        .on_action({
                            let st = state.clone();
                            move |_: &Escape, _w: &mut Window, cx: &mut App| {
                                st.update(cx, |s, cx| {
                                    if s.end_value_edit_state() {
                                        cx.notify();
                                    }
                                });
                            }
                        })
                        .child(Input::new(&editor).id(edit_key.clone()).w(px(120.)))
                        .into_any_element(),
                    _ => {
                        let p_v = panel_entity.clone();
                        let lid_v = lid_graph.clone();
                        let path_v = path.clone();
                        div()
                            .id(SharedString::from(format!(
                                "graph_val_pill_{}_{}_{}",
                                lid_graph, path_tag, ms
                            )))
                            .test_support()
                            .cursor_pointer()
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(ae::control())
                            .text_color(ae::text())
                            .hover(|s| s.bg(ae::hover()))
                            .text_xs()
                            .on_mouse_down(MouseButton::Left, move |_e, window, cx| {
                                p_v.update(cx, |this, cx| {
                                    this.begin_graph_key_value_edit(
                                        &lid_v, &path_v, ms, window, cx,
                                    );
                                });
                            })
                            .child(val_text.unwrap_or_else(|| "—".to_string()))
                            .into_any_element()
                    }
                };
                let mut row = h_flex().gap_1().items_center();
                row = row
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(ae::amber())
                            .child(format!("◆ {label}")),
                    )
                    .child(value_child);
                for ease in [
                    KeyEase::Linear,
                    KeyEase::EaseIn,
                    KeyEase::EaseOut,
                    KeyEase::Hold,
                ] {
                    let s_e = state.clone();
                    let lid_e = lid_graph.clone();
                    let path_e = path.clone();
                    let on = is_active(ease);
                    row = row.child(
                        div()
                            .id(SharedString::from(format!(
                                "graph_ease_{}_{}_{}_{}",
                                ease.slug(),
                                lid_graph,
                                path_tag,
                                ms
                            )))
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .bg(if on { ae::accent() } else { ae::control() })
                            .text_color(if on { ae::on_accent() } else { ae::text() })
                            .hover(|s| s.bg(ae::hover()))
                            .text_xs()
                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                s_e.update(cx, |s, cx| {
                                    s.set_graph_key_easing(&lid_e, &path_e, at_s, ease);
                                    cx.notify();
                                });
                            })
                            .child(ease.label()),
                    );
                }
                row.into_any_element()
            }
            None => div()
                .text_xs()
                .text_color(ae::dim())
                .child(key_info.clone())
                .into_any_element(),
        }
    };

    // Graph canvas: min-height plot area that grows with the panel (AE graph pane).
    let mut plot = div()
        .id("graph_plot")
        .test_support()
        .flex_1()
        .min_h(px(GRAPH_PLOT_H))
        .relative()
        .bg(ae::c141414());

    // Grid: horizontal quarters + per-second verticals across the VIEW.
    if show_grid {
        for frac in [0.25f32, 0.5, 0.75] {
            plot = plot.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(relative(frac))
                    .h(px(1.))
                    .bg(ae::c2e2e2e()),
            );
        }
        let span_secs = (view.t1 - view.t0).max(0.5);
        let step = ((span_secs / 12.0).ceil().max(1.0)) as i64;
        let mut s = view.t0.ceil() as i64;
        if s < 1 {
            s = step;
        }
        while (s as f64) < view.t1 {
            let f = ((s as f64 - view.t0) / tspan) as f32;
            plot = plot.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(f))
                    .w(px(1.))
                    .bg(ae::c262626()),
            );
            s += step;
        }
    }

    // Background seek on plot area (below curves/keys so keys stay clickable).
    // Mapped across the VIEW so Fit Sel seeks precisely. A press that turns
    // into a drag becomes a marquee instead (key handlers run first, so a
    // press on a key never starts one — see the graph_drag guard).
    let p_plot_prep = panel_entity.clone();
    let p_plot_down = panel_entity.clone();
    let s_seek = state.clone();
    let v_t0 = view.t0;
    let v_tspan = tspan;
    let mq_view = view;
    plot = plot
        .cursor_col_resize()
        .on_prepaint(move |bounds, _window, cx| {
            let ox = bounds.origin.x / px(1.0);
            let oy = bounds.origin.y / px(1.0);
            let w = bounds.size.width / px(1.0);
            let h = bounds.size.height / px(1.0);
            p_plot_prep.update(cx, |this, _cx| {
                this.graph_plot_origin_x = ox;
                this.graph_plot_origin_y = oy;
                this.graph_plot_width = w;
                this.graph_plot_height = h;
            });
        })
        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
            let mx = event.position.x / px(1.0);
            let my = event.position.y / px(1.0);
            let (ox, oy, w, h, key_won) = {
                let p = p_plot_down.read(cx);
                (
                    p.graph_plot_origin_x,
                    p.graph_plot_origin_y,
                    p.graph_plot_width,
                    p.graph_plot_height,
                    // Key AND tangent handles bubble through here: either
                    // winning the press means hands off (no seek, no
                    // marquee) or handle grabs jump the playhead and the
                    // release clobbers the selection.
                    p.graph_drag.is_some() || p.graph_tan_drag.is_some(),
                )
            };
            if key_won {
                return;
            }
            // Press seeks immediately (unchanged); a drag reframes it as a
            // marquee on first move.
            let frac = ((mx - ox) / w.max(1.0)).clamp(0.0, 1.0) as f64;
            let target = v_t0 + frac * v_tspan;
            s_seek.update(cx, |s, cx| {
                s.seek(target);
                cx.notify();
            });
            let fx = ((mx - ox) / w.max(1.0)).clamp(0.0, 1.0);
            let fy = ((my - oy) / h.max(1.0)).clamp(0.0, 1.0);
            p_plot_down.update(cx, |this, cx| {
                this.graph_marquee = Some(GraphMarquee {
                    fx0: fx,
                    fy0: fy,
                    fx1: fx,
                    fy1: fy,
                    view: mq_view,
                    add: event.modifiers.shift,
                });
                cx.notify();
            });
        });

    // Curves and tangent handles rendered as smooth GPU paths via canvas:
    // solid continuous stroked lines like every standard graph editor.
    let speed_tab = tab == GraphTab::Speed;
    let mut curves_to_draw = Vec::new();
    for (vi, &si) in visible_idx.iter().enumerate() {
        let se = &series[si];
        let dimmed = !is_focused(&se.path);
        let vals = if speed_tab {
            &speed_per_series[vi]
        } else {
            &values_per_series[vi]
        };
        if vals.len() < 2 {
            continue;
        }
        let mut pts = Vec::with_capacity(vals.len());
        for (i, v) in vals.iter().enumerate() {
            let t = i as f64 / (SAMPLES - 1) as f64 * duration;
            let (x, y) = if speed_tab {
                (x_of(t), sy_of(*v))
            } else {
                (x_of(t), y_of(*v))
            };
            pts.push((x, y));
        }
        let scol = if dimmed {
            Rgba {
                r: se.color.0,
                g: se.color.1,
                b: se.color.2,
                a: 0.35,
            }
        } else {
            Rgba {
                r: se.color.0,
                g: se.color.1,
                b: se.color.2,
                a: 1.0,
            }
        };
        curves_to_draw.push(GraphCurveData {
            color: scol,
            dimmed,
            points: pts,
        });
    }

    let mut handles_to_draw: Vec<GraphHandleData> = Vec::new();
    if show_keys && !speed_tab {
        if let Some(i) = focus_idx {
            let se = &series[i];
            for (ki, k) in se.keys.iter().enumerate() {
                if k.interp != project::KeyframeInterpolation::Bezier {
                    continue;
                }
                if k.t < view.t0 - half_frame2 || k.t > view.t1 + half_frame2 {
                    continue;
                }
                let kx = x_of(k.t);
                let ky = y_of(k.v);
                if ki > 0 {
                    let p = &se.keys[ki - 1];
                    if k.t - p.t > 1e-6 {
                        let seg_t = k.t - p.t;
                        let seg_v = k.v - p.v;
                        let (hx, hy) = k.in_tan.unwrap_or((0.67, 0.67));
                        let ht = p.t + hx as f64 * seg_t;
                        let hv = p.v + hy * seg_v;
                        handles_to_draw.push(GraphHandleData {
                            color: ae::amber(),
                            kx,
                            ky,
                            hx: x_of(ht),
                            hy: y_of(hv),
                        });
                    }
                }
                if ki + 1 < se.keys.len() {
                    let n = &se.keys[ki + 1];
                    if n.t - k.t > 1e-6 {
                        let seg_t = n.t - k.t;
                        let seg_v = n.v - k.v;
                        let (hx, hy) = k.out_tan.unwrap_or((0.33, 0.33));
                        let ht = k.t + hx as f64 * seg_t;
                        let hv = k.v + hy * seg_v;
                        handles_to_draw.push(GraphHandleData {
                            color: ae::amber(),
                            kx,
                            ky,
                            hx: x_of(ht),
                            hy: y_of(hv),
                        });
                    }
                }
            }
        }
    }

    plot = plot.child(
        gpui::canvas(
            move |bounds: gpui::Bounds<gpui::Pixels>, _window, _cx| bounds,
            {
                let curves_to_draw = curves_to_draw.clone();
                let handles_to_draw = handles_to_draw.clone();
                move |_bounds, plot_bounds: gpui::Bounds<gpui::Pixels>, window, _cx| {
                    let w = (plot_bounds.size.width / gpui::px(1.0)).max(1.0);
                    let h = (plot_bounds.size.height / gpui::px(1.0)).max(1.0);
                    let ox = plot_bounds.origin.x / gpui::px(1.0);
                    let oy = plot_bounds.origin.y / gpui::px(1.0);

                    // 1. Draw smooth continuous curves
                    for curve in &curves_to_draw {
                        if curve.points.len() < 2 {
                            continue;
                        }
                        let p_start = gpui::point(
                            gpui::px(ox + curve.points[0].0 * w),
                            gpui::px(oy + (1.0 - curve.points[0].1) * h),
                        );
                        let mut path = gpui::Path::new(p_start);
                        for seg in curve.points.windows(2) {
                            let p0 = gpui::point(
                                gpui::px(ox + seg[0].0 * w),
                                gpui::px(oy + (1.0 - seg[0].1) * h),
                            );
                            let p1 = gpui::point(
                                gpui::px(ox + seg[1].0 * w),
                                gpui::px(oy + (1.0 - seg[1].1) * h),
                            );
                            draw_line_segment(
                                &mut path,
                                p0,
                                p1,
                                if curve.dimmed { 1.5 } else { 2.5 },
                            );
                        }
                        window.paint_path(path, curve.color);
                    }

                    // 2. Draw continuous solid tangent leader lines
                    for handle in &handles_to_draw {
                        let p_key = gpui::point(
                            gpui::px(ox + handle.kx * w),
                            gpui::px(oy + (1.0 - handle.ky) * h),
                        );
                        let p_tan = gpui::point(
                            gpui::px(ox + handle.hx * w),
                            gpui::px(oy + (1.0 - handle.hy) * h),
                        );
                        let mut path = gpui::Path::new(p_key);
                        draw_line_segment(&mut path, p_key, p_tan, 1.5);
                        window.paint_path(path, handle.color);
                    }
                }
            },
        )
        .absolute()
        .size_full(),
    );

    // Playhead (red line + square handle, AE style).
    plot = plot
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(1.))
                .bg(ae::danger())
                .left(relative(playhead_x)),
        )
        .child(
            div()
                .absolute()
                .top(px(0.))
                .left(relative(playhead_x))
                .ml(px(-4.))
                .w(px(9.))
                .h(px(9.))
                .rounded_sm()
                .bg(ae::danger()),
        );

    // Marquee rect (AE rubber band): fractions render directly, so the box
    // always matches the selection math below regardless of plot size.
    if let Some(mq) = gui.marquee.clone() {
        let (fx0, fx1) = if mq.fx0 <= mq.fx1 {
            (mq.fx0, mq.fx1)
        } else {
            (mq.fx1, mq.fx0)
        };
        let (fy0, fy1) = if mq.fy0 <= mq.fy1 {
            (mq.fy0, mq.fy1)
        } else {
            (mq.fy1, mq.fy0)
        };
        plot = plot.child(
            div()
                .id("graph_marquee")
                .test_support()
                .absolute()
                .left(relative(fx0.clamp(0.0, 1.0)))
                .right(relative((1.0 - fx1).clamp(0.0, 1.0)))
                .top(relative(fy0.clamp(0.0, 1.0)))
                .bottom(relative((1.0 - fy1).clamp(0.0, 1.0)))
                .border_1()
                .border_color(ae::amber())
                .bg(Rgba {
                    r: 1.0,
                    g: 0.62,
                    b: 0.04,
                    a: 0.08,
                }),
        );
    }

    // Keyframes: click-drag moves time + value (Value tab), right-click
    // cycles interpolation. Selected keys (dragged or at playhead) render
    // white. The Speed tab is view-only.
    if show_keys {
        for &si in &visible_idx {
            let se = &series[si];
            let focused_here = is_focused(&se.path);
            for k in &se.keys {
                if k.t < view.t0 - half_frame2 || k.t > view.t1 + half_frame2 {
                    continue;
                }
                let x = x_of(k.t);
                let dragging_this = gdrag
                    .as_ref()
                    .map(|gd| {
                        gd.layer_id == lid_graph
                            && gd.path == se.path
                            && (gd.at_s - k.t).abs() <= half_frame2
                    })
                    .unwrap_or(false);
                let at_playhead = (k.t - current_time).abs() <= half_frame2;
                let in_selection = gui.sel_keys.iter().any(|s| {
                    s.0 == lid_graph && s.1 == se.path && (s.2 - k.t).abs() <= half_frame2
                });
                let selected = dragging_this || at_playhead || in_selection;
                let (glyph, glyph_col): (&str, Rgba) = if selected {
                    ("◆", ae::white())
                } else {
                    match k.interp {
                        project::KeyframeInterpolation::Linear => ("◆", ae::fog()),
                        project::KeyframeInterpolation::Bezier => ("●", ae::pearl()),
                        project::KeyframeInterpolation::Hold => ("■", ae::mist()),
                    }
                };
                let y = if speed_tab {
                    sy_of(series_speed_at(&lid_graph, &se.path, k.t))
                } else {
                    y_of(k.v)
                };
                if speed_tab {
                    plot = plot.child(
                        div()
                            .absolute()
                            .left(relative(x))
                            .top(relative(1.0 - y))
                            .ml(px(-8.))
                            .mt(px(-9.))
                            .w(px(16.))
                            .h(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .font_bold()
                            .text_color(glyph_col)
                            .opacity(if focused_here { 1.0 } else { 0.45 })
                            .child(glyph),
                    );
                    continue;
                }
                let p_down = panel_entity.clone();
                let s_down_ck = state.clone();
                let lid_k = lid_graph.clone();
                let path_k = se.path.clone();
                let at_s = k.t;
                let lid_r = lid_graph.clone();
                let path_r = se.path.clone();
                let p_rsel = panel_entity.clone();
                plot = plot.child(
                    div()
                        .id(SharedString::from(format!(
                            "graph_key_{}_{}_{}",
                            lid_graph,
                            se.path.replace(['.', ':'], "_"),
                            (k.t * 1000.0).round() as i64
                        )))
                        .test_support()
                        .absolute()
                        .left(relative(x))
                        .top(relative(1.0 - y))
                        .ml(px(-8.))
                        .mt(px(-9.))
                        .w(px(16.))
                        .h(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .font_bold()
                        .cursor_pointer()
                        .text_color(glyph_col)
                        .opacity(if focused_here { 1.0 } else { 0.45 })
                        .hover(|s| s.text_color(ae::white()))
                        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                            let cxp = event.position.x / px(1.0);
                            let cyp = event.position.y / px(1.0);
                            let add = event.modifiers.shift;
                            s_down_ck.update(cx, |s, cx| {
                                s.checkpoint();
                                s.preview_fast = true;
                                cx.notify();
                            });
                            p_down.update(cx, |this, cx| {
                                let one = (lid_k.clone(), path_k.clone(), at_s);
                                let is_member = |s: &(String, String, f64)| {
                                    s.0 == one.0
                                        && s.1 == one.1
                                        && (s.2 - at_s).abs() <= half_frame2
                                };
                                let mut sel = this.graph_sel_keys.clone();
                                // Shift toggles membership without dragging;
                                // plain press keeps a member set (multi-move
                                // armed) or selects just this key.
                                let mut start_drag = true;
                                if add {
                                    if let Some(pos) = sel.iter().position(&is_member) {
                                        sel.remove(pos);
                                        start_drag = false;
                                    } else {
                                        sel.push(one.clone());
                                    }
                                } else if !sel.iter().any(&is_member) {
                                    sel = vec![one.clone()];
                                }
                                let followers = sel
                                    .iter()
                                    .filter(|s| !is_member(s))
                                    .map(|s| (s.0.clone(), s.1.clone(), s.2))
                                    .collect();
                                this.graph_sel_keys = sel;
                                this.graph_drag = start_drag.then(|| GraphKeyDrag {
                                    layer_id: lid_k.clone(),
                                    path: path_k.clone(),
                                    at_s,
                                    last_x: cxp,
                                    last_y: cyp,
                                    v_min: view.v0,
                                    v_max: view.v1,
                                    duration,
                                    span: tspan,
                                    moved: false,
                                    followers,
                                });
                                cx.notify();
                            });
                        })
                        .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                            let pos = event.position;
                            p_rsel.update(cx, |this, cx| {
                                // Right-click selects the key when it is not
                                // part of the selection, then offers
                                // interpolation / easing / delete.
                                let one = (lid_r.clone(), path_r.clone(), at_s);
                                let is_member = |s: &(String, String, f64)| {
                                    s.0 == one.0
                                        && s.1 == one.1
                                        && (s.2 - at_s).abs() <= half_frame2
                                };
                                if !this.graph_sel_keys.iter().any(&is_member) {
                                    this.graph_sel_keys = vec![one];
                                }
                                this.open_context_menu(
                                    ContextMenuTarget::Keyframe {
                                        layer_id: lid_r.clone(),
                                        prop_path: path_r.clone(),
                                        at_s,
                                    },
                                    pos,
                                );
                                cx.notify();
                            });
                        })
                        .child(glyph),
                );
            }
        }
    }

    // Bezier tangent handles for the focused series (Value tab): drag to
    // reshape the curve (Auto/linear defaults show until touched).
    if show_keys && !speed_tab {
        if let Some(i) = focus_idx {
            let se = &series[i];
            for (ki, k) in se.keys.iter().enumerate() {
                if k.interp != project::KeyframeInterpolation::Bezier {
                    continue;
                }
                if k.t < view.t0 - half_frame2 || k.t > view.t1 + half_frame2 {
                    continue;
                }
                let mut handles: Vec<GraphHandleDescriptor> = Vec::new();
                if ki > 0 {
                    let p = &se.keys[ki - 1];
                    if k.t - p.t > 1e-6 {
                        let seg_t = k.t - p.t;
                        let seg_v = k.v - p.v;
                        let (hx, hy) = k.in_tan.unwrap_or((0.67, 0.67));
                        handles.push(GraphHandleDescriptor {
                            is_in: true,
                            hx,
                            hy,
                            start_t: p.t,
                            start_v: p.v,
                            seg_t,
                            seg_v,
                        });
                    }
                }
                if ki + 1 < se.keys.len() {
                    let n = &se.keys[ki + 1];
                    if n.t - k.t > 1e-6 {
                        let seg_t = n.t - k.t;
                        let seg_v = n.v - k.v;
                        let (hx, hy) = k.out_tan.unwrap_or((0.33, 0.33));
                        handles.push(GraphHandleDescriptor {
                            is_in: false,
                            hx,
                            hy,
                            start_t: k.t,
                            start_v: k.v,
                            seg_t,
                            seg_v,
                        });
                    }
                }
                for hd in handles {
                    let ht = hd.start_t + hd.hx as f64 * hd.seg_t;
                    let hv = hd.start_v + hd.hy * hd.seg_v;
                    let (hx_r, hy_r) = (x_of(ht), y_of(hv));
                    let (is_in, hx, hy, seg_t, seg_v) =
                        (hd.is_in, hd.hx, hd.hy, hd.seg_t, hd.seg_v);
                    let p_tan = panel_entity.clone();
                    let s_tan = state.clone();
                    let lid_t = lid_graph.clone();
                    let path_t = se.path.clone();
                    let at_s = k.t;
                    let side = if is_in { "in" } else { "out" };
                    plot = plot.child(
                        div()
                            .id(SharedString::from(format!(
                                "graph_tan_{}_{}_{}_{}",
                                lid_graph,
                                se.path.replace(['.', ':'], "_"),
                                (k.t * 1000.0).round() as i64,
                                side
                            )))
                            .test_support()
                            .absolute()
                            .left(relative(hx_r))
                            .top(relative(1.0 - hy_r))
                            .ml(px(-7.))
                            .mt(px(-7.))
                            .w(px(14.))
                            .h(px(14.))
                            .rounded_sm()
                            .border_2()
                            .border_color(ae::amber())
                            .bg(Rgba {
                                r: 1.0,
                                g: 0.62,
                                b: 0.04,
                                a: 0.35,
                            })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                                let cxp = event.position.x / px(1.0);
                                let cyp = event.position.y / px(1.0);
                                s_tan.update(cx, |s, cx| {
                                    s.checkpoint();
                                    s.preview_fast = true;
                                    cx.notify();
                                });
                                p_tan.update(cx, |this, cx| {
                                    this.graph_tan_drag = Some(GraphTangentDrag {
                                        layer_id: lid_t.clone(),
                                        path: path_t.clone(),
                                        at_s,
                                        is_in,
                                        hx,
                                        hy,
                                        seg_t,
                                        seg_v,
                                        last_x: cxp,
                                        last_y: cyp,
                                        span: tspan,
                                        vspan,
                                        moved: false,
                                    });
                                    cx.notify();
                                });
                            })
                            .child(""),
                    );
                }
            }
        }
    }

    // Tooltip pinned to the selected key (value + speed + influence row).
    if let Some((line1, line2, tx, ty, _spd)) = tooltip.clone() {
        let ty_px = (1.0 - ty) * GRAPH_PLOT_H - 52.0;
        plot = plot.child(
            div()
                .id("graph_tooltip")
                .test_support()
                .absolute()
                .left(relative(tx.clamp(0.0, 0.72)))
                .top(px(ty_px.max(2.0)))
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(ae::void())
                .border_1()
                .border_color(ae::amber())
                .text_xs()
                .child(div().font_medium().text_color(ae::timecode()).child(line1))
                .child(div().text_color(ae::amber()).child(line2)),
        );
    }

    // Value axis gutter (5 ticks with the focused unit, AE style).
    let axis_unit = focus_idx.map(|i| graph_unit(&series[i].path)).unwrap_or("");
    let (axis_lo, axis_hi) = if speed_tab {
        (s_min, s_max)
    } else {
        (view.v0, view.v1)
    };
    let mut axis = v_flex()
        .w(px(64.))
        .min_h(px(GRAPH_PLOT_H))
        .flex_none()
        .justify_between()
        .py_1()
        .pr_2()
        .text_xs()
        .text_color(ae::dim());
    for r in [1.0f32, 0.75, 0.5, 0.25, 0.0] {
        let v = axis_lo + (axis_hi - axis_lo) * r;
        axis = axis.child(div().child(format!("{v:.0} {axis_unit}")));
    }

    // Time ruler across the view (AE `00:01s (30f)` ticks).
    let mut ruler = div()
        .id("graph_ruler")
        .test_support()
        .w_full()
        .h(px(18.))
        .flex_none()
        .relative()
        .text_xs()
        .text_color(ae::dim());
    {
        let span_secs = view.t1 - view.t0;
        let step = ((span_secs / 8.0).ceil().max(1.0)) as i64;
        let mut s = (view.t0.ceil() as i64).max(0);
        if s == 0 {
            s = 0;
        }
        while (s as f64) <= view.t1 + 1e-6 {
            let f = ((s as f64 - view.t0) / tspan) as f32;
            let tc = TimeCode::from_seconds(s.max(0) as f64, fps);
            let fr = (s.max(0) as f64 * fps).round() as i64;
            ruler = ruler.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(f.clamp(0.0, 0.92)))
                    .child(format!("{tc} ({fr}f)")),
            );
            s += step;
            if step <= 0 {
                break;
            }
        }
    }

    // Quick actions for the focused key under the playhead.
    let s_add2 = state.clone();
    let lid_add2 = lid_graph.clone();
    let focus_add2 = spline_prop.clone();
    let focus_label = if focus_add2.is_empty() {
        "opacity".to_string()
    } else {
        focus_add2.clone()
    };

    v_flex()
        .id("spline_graph_scroll")
        .test_support()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .bg(ae::bg())
        .text_color(ae::text())
        .child(header)
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    // Legend: left-side vertical properties hierarchy (AE Graph Editor style),
                    // so graphed properties align on the left rather than squishing the plot vertically.
                    v_flex()
                        .id("graph_legend_scroll")
                        .test_support()
                        .w(px(220.))
                        .flex_none()
                        .h_full()
                        .border_r_1()
                        .border_color(ae::border())
                        .bg(ae::panel())
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(legend)
                )
                .child(
                    v_flex()
                        .flex_1()
                .min_h_0()
                .min_w_0()
                .px_2()
                .py_1()
                .gap_1()
                .child(ruler)
                .child(h_flex().flex_1().min_h_0().gap_0().child(axis).child(plot))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .child(
                            div()
                                .text_xs()
                                .text_color(ae::dim())
                                .child("Ease/Animate:"),
                        )
                        .child(easing_row)
                                .child(
                                    div()
                                        .cursor_pointer()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(ae::control())
                                        .hover(|s| s.bg(ae::hover()))
                                        .text_xs()
                                        .text_color(ae::text())
                                        .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                            let lid = lid_add2.clone();
                                            let prop = focus_add2.clone();
                                            let prop = if prop.is_empty() { "opacity".to_string() } else { prop };
                                            s_add2.update(cx, |s, cx| {
                                                s.toggle_layer_keyframe_at_current_time(&lid, &prop);
                                                cx.notify();
                                            });
                                        })
                                        .child(format!("◆ Key {focus_label} @ playhead")),
                                )
                                .child(sel_ease_bar)
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(ae::dim())
                                        .child(if speed_tab {
                                            "Speed Graph is view-only — switch to Value Graph to drag keys"
                                        } else {
                                            "Click-drag diamonds to move time + value · right-click cycles interp"
                                        }),
                                ),
                        ),
                ),
        )
        .into_any_element()
}

struct TimelineLayerRowArgs<'a> {
    idx: usize,
    layer: &'a project::Layer,
    state: &'a EditorState,
    current_tc: project::TimeCode,
    fps: f64,
    current_time_secs: f64,
    t_start: f64,
    visible_duration: f64,
    playhead_percent: f32,
    panel_entity: &'a Entity<TimelinePanel>,
}

/// One timeline layer track: main row plus any expanded property rows.
fn render_timeline_layer_row(
    panel: &mut TimelinePanel,
    args: TimelineLayerRowArgs<'_>,
    cx: &App,
) -> Vec<Div> {
    let TimelineLayerRowArgs {
        idx,
        layer,
        state,
        current_tc,
        fps,
        current_time_secs,
        t_start,
        visible_duration,
        playhead_percent,
        panel_entity,
    } = args;
    let mut rows: Vec<Div> = Vec::new();
    let is_selected = state.selected_layer_id.as_deref() == Some(&layer.id);
    let label_color = layer.label_color(idx);
    let is_layer_exp = panel.expanded_layers.contains(&layer.id);

    let sel_state = panel.state.clone();
    let vis_state = panel.state.clone();
    let solo_state = panel.state.clone();
    let lock_state = panel.state.clone();

    let lid = layer.id.clone();
    let lid_vis = layer.id.clone();
    let lid_solo = layer.id.clone();
    let lid_lock = layer.id.clone();

    let p_twirl = panel_entity.clone();
    let lid_twirl = layer.id.clone();

    let in_sec = layer.in_point.seconds();
    let out_sec = layer.out_point.seconds();
    let in_ratio = (((in_sec - t_start) / visible_duration) * 100.0) as f32;
    let out_ratio = (((out_sec - t_start) / visible_duration) * 100.0) as f32;
    let span_w = (out_ratio - in_ratio).max(2.0);
    let span_left = in_ratio;

    // --- 1. Main Layer Row ---
    let mut left_col = h_flex()
        .w(px(380.))
        .h(px(26.))
        .px_2()
        .border_r_1()
        .border_color(cx.theme().border)
        .items_center()
        .justify_between()
        .text_xs()
        .cursor_pointer()
        .overflow_hidden();

    if is_selected {
        left_col = left_col
            .bg(ae::span())
            .border_l_2()
            .border_color(ae::accent())
            .text_color(ae::white());
    } else {
        left_col = left_col
            .bg(if idx % 2 == 0 {
                ae::bg()
            } else {
                ae::c101013()
            })
            .text_color(ae::text())
            .hover(|s| s.bg(ae::hover()));
    }

    let p_layer_ctx = panel_entity.clone();
    let lid_layer_ctx = layer.id.clone();
    let p_reorder = panel_entity.clone();
    let p_reorder_hover = panel_entity.clone();
    let lid_reorder = layer.id.clone();
    let row_idx = idx;
    // Drop indicator: accent line above the hovered row.
    if panel.reorder_hover == Some(idx)
        && panel
            .reorder_drag
            .as_ref()
            .map(|(id, _)| id != &layer.id)
            .unwrap_or(false)
    {
        left_col = left_col.border_t_2().border_color(ae::fog());
    }
    let left_col = left_col
        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
            let start_y = event.position.y / px(1.0);
            sel_state.update(cx, |s, cx| {
                s.select_layer(Some(lid.clone()));
                cx.notify();
            });
            // Arm a potential reorder drag (commits on mouseup
            // over another row; plain clicks just select).
            p_reorder.update(cx, |this, cx| {
                this.reorder_drag = Some((lid_reorder.clone(), row_idx));
                this.reorder_hover = None;
                this.reorder_start_y = start_y;
                cx.notify();
            });
        })
        .on_mouse_move(move |event, _window, cx| {
            // Another row hovered mid-drag → drop target.
            let y = event.position.y / px(1.0);
            p_reorder_hover.update(cx, |this, cx| {
                if let Some((_, from)) = this.reorder_drag.clone() {
                    if (y - this.reorder_start_y).abs() > 4.0
                        && from != row_idx
                        && this.reorder_hover != Some(row_idx)
                    {
                        this.reorder_hover = Some(row_idx);
                        cx.notify();
                    }
                }
            });
        })
        .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
            let pos = event.position;
            p_layer_ctx.update(cx, |this, cx| {
                this.open_context_menu(ContextMenuTarget::Layer(lid_layer_ctx.clone()), pos);
                cx.notify();
            });
        })
        .child(
            h_flex()
                .gap_0p5()
                .items_center()
                // Twirl arrow
                .child(
                    div()
                        .cursor_pointer()
                        .w(px(12.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.text_color(ae::fog()))
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            p_twirl.update(cx, |this, cx| {
                                this.toggle_layer_expanded(&lid_twirl);
                                cx.notify();
                            });
                        })
                        .child(if is_layer_exp { "▾" } else { "▸" }),
                )
                // Visibility (Eye)
                .child(
                    div()
                        .cursor_pointer()
                        .text_color(if layer.visible {
                            cx.theme().foreground
                        } else {
                            cx.theme().muted_foreground
                        })
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            vis_state.update(cx, |s, cx| {
                                s.toggle_layer_visibility(&lid_vis);
                                cx.notify();
                            });
                        })
                        .child(icon_box(if layer.visible {
                            IconName::Eye
                        } else {
                            IconName::EyeOff
                        })),
                )
                // Lock
                .child(
                    div()
                        .cursor_pointer()
                        .text_color(if layer.locked {
                            ae::amber()
                        } else {
                            ae::dimmed()
                        })
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            lock_state.update(cx, |s, cx| {
                                s.toggle_layer_lock(&lid_lock);
                                cx.notify();
                            });
                        })
                        .child(icon_box(IconName::Lock)),
                )
                // Solo
                .child(
                    div()
                        .cursor_pointer()
                        .px_1()
                        .rounded_sm()
                        .font_bold()
                        .text_xs()
                        .bg(if layer.is_solo() {
                            ae::accent()
                        } else {
                            ae::control()
                        })
                        .text_color(if layer.is_solo() { ae::bg() } else { ae::dim() })
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            solo_state.update(cx, |s, cx| {
                                s.toggle_layer_solo(&lid_solo);
                                cx.notify();
                            });
                        })
                        .child("S"),
                )
                // AE Color Tag Swatch
                .child(div().w(px(10.)).h(px(10.)).rounded_sm().bg(Rgba {
                    r: label_color.r,
                    g: label_color.g,
                    b: label_color.b,
                    a: label_color.a,
                }))
                // Layer Name (reorder via drag-and-drop onto rows)
                .child(
                    div().max_w(px(72.)).truncate().font_semibold().child(
                        if panel
                            .layer_rename
                            .as_ref()
                            .is_some_and(|e| e.target == layer.id)
                        {
                            gpui_kit::component::input::Input::new(
                                &panel.layer_rename.as_ref().unwrap().editor,
                            )
                            .text_xs()
                            .into_any_element()
                        } else {
                            div().child(layer.name.clone()).into_any_element()
                        },
                    ),
                ),
        )
        // Right controls: Mode, Matte, Parent, Delete
        .child(
            h_flex()
                .gap_0p5()
                .items_center()
                // Blend Mode (kit Combobox).
                .child(
                    div()
                        .id(SharedString::from(format!("tl_blend_{}", layer.id)))
                        .test_support()
                        .w(px(68.))
                        .overflow_hidden()
                        .child({
                            let key = format!("tl_blend_{}", layer.id);
                            if let Some(cb) = panel.tl_combos.get(&key) {
                                Combobox::new(cb)
                                    .menu_width(px(260.))
                                    .xsmall()
                                    .into_any_element()
                            } else {
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(layer.blend_mode.as_str())
                                    .into_any_element()
                            }
                        }),
                )
                // Track Matte (kit Combobox).
                .child(
                    div()
                        .id(SharedString::from(format!("tl_matte_{}", layer.id)))
                        .test_support()
                        .w(px(60.))
                        .overflow_hidden()
                        .child({
                            let key = format!("tl_matte_{}", layer.id);
                            if let Some(cb) = panel.tl_combos.get(&key) {
                                Combobox::new(cb)
                                    .menu_width(px(260.))
                                    .xsmall()
                                    .into_any_element()
                            } else {
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(track_matte_label(layer.matte_mode))
                                    .into_any_element()
                            }
                        }),
                )
                // Parent picker: any layer can parent any other
                // (except itself and its own descendants, which
                // would cycle). (Un)parenting preserves the
                // child's world transform.
                .child(
                    div()
                        .id(SharedString::from(format!("parent_picker_{}", layer.id)))
                        .test_support()
                        .w(px(84.))
                        .overflow_hidden()
                        .child({
                            let key = format!("tl_parent_{}", layer.id);
                            if let Some(cb) = panel.tl_combos.get(&key) {
                                Combobox::new(cb)
                                    .menu_width(px(260.))
                                    .xsmall()
                                    .into_any_element()
                            } else {
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(
                                        layer
                                            .parent_id
                                            .clone()
                                            .unwrap_or_else(|| "None".to_string()),
                                    )
                                    .into_any_element()
                            }
                        }),
                ),
        );

    let span_state = panel.state.clone();
    let lid_span = layer.id.clone();
    let p_layer_rclick = panel_entity.clone();
    let lid_rclick = layer.id.clone();

    // Drag-start clones for trim-in, body-slip, trim-out
    let p_drag_tin = panel_entity.clone();
    let lid_drag_tin = layer.id.clone();
    let s_drag_tin = panel.state.clone();
    let p_drag_slip = panel_entity.clone();
    let lid_drag_slip = layer.id.clone();
    let s_drag_slip = panel.state.clone();
    let p_drag_tout = panel_entity.clone();
    let lid_drag_tout = layer.id.clone();
    let s_drag_tout = panel.state.clone();
    let layer_in_frame = layer.in_point.frames();
    let layer_out_frame = layer.out_point.frames();

    let mut layer_kf_times: Vec<f64> = Vec::new();
    for k in layer.transform.anchor_point.keyframes() {
        layer_kf_times.push(k.time_seconds());
    }
    for k in layer.transform.position.keyframes() {
        layer_kf_times.push(k.time_seconds());
    }
    for k in layer.transform.scale.keyframes() {
        layer_kf_times.push(k.time_seconds());
    }
    for k in layer.transform.rotation.keyframes() {
        layer_kf_times.push(k.time_seconds());
    }
    for p in [
        &layer.transform.position_z,
        &layer.transform.anchor_z,
        &layer.transform.rotation_x,
        &layer.transform.rotation_y,
    ] {
        for k in p.keyframes() {
            layer_kf_times.push(k.time_seconds());
        }
    }
    for k in layer.opacity.keyframes() {
        layer_kf_times.push(k.time_seconds());
    }
    for fx in &layer.effects {
        for decl in fx.declarations() {
            if let Some(p) = fx.get_param_property(&decl.field) {
                for k in p.keyframes() {
                    layer_kf_times.push(k.time_seconds());
                }
            } else if let Some(c) = fx.get_color_property(&decl.field) {
                for k in c.keyframes() {
                    layer_kf_times.push(k.time_seconds());
                }
            } else if let Some(b) = fx.get_bool_property(&decl.field) {
                for k in b.keyframes() {
                    layer_kf_times.push(k.time_seconds());
                }
            }
        }
    }
    for m in &layer.masks {
        for k in m.path.keyframes() {
            layer_kf_times.push(k.time_seconds());
        }
        for k in m.feather.keyframes() {
            layer_kf_times.push(k.time_seconds());
        }
        for k in m.opacity.keyframes() {
            layer_kf_times.push(k.time_seconds());
        }
        for k in m.expansion.keyframes() {
            layer_kf_times.push(k.time_seconds());
        }
    }
    layer_kf_times.sort_by(|a, b| a.total_cmp(b));
    let kf_dedup_tol = 0.5 / fps.max(1.0);
    layer_kf_times.dedup_by(|a, b| (*a - *b).abs() <= kf_dedup_tol);

    let audio_waveform: Option<AnyElement> =
        if let project::LayerSource::Audio { asset_id } = &layer.source {
            state
                .project
                .get_asset(asset_id)
                .map(|asset| crate::audio::waveform_peaks(&asset.path, 72))
                .map(|peaks| {
                    h_flex()
                        .id(SharedString::from(format!("track_wave_{}", layer.id)))
                        .test_support()
                        .flex_1()
                        .h_full()
                        .items_center()
                        .gap(px(1.))
                        .px_1()
                        .overflow_hidden()
                        .children(peaks.into_iter().map(|p| {
                            div()
                                .flex_1()
                                .min_w(px(1.))
                                .h(relative((p * 0.9).clamp(0.08, 1.0)))
                                .rounded_sm()
                                .bg(Rgba {
                                    r: 1.0,
                                    g: 1.0,
                                    b: 1.0,
                                    a: 0.55,
                                })
                        }))
                        .into_any_element()
                })
        } else {
            None
        };

    let mut track_col = div()
        .flex_1()
        .h(px(26.))
        .relative()
        .overflow_hidden()
        .child(
            // Layer span bar
            h_flex()
                .id(SharedString::from(format!("track_span_{}", layer.id)))
                .test_support()
                .absolute()
                .top(px(3.))
                .bottom(px(3.))
                .left(relative(span_left / 100.0))
                .w(relative(span_w / 100.0))
                .rounded_md()
                .bg(Rgba {
                    r: label_color.r,
                    g: label_color.g,
                    b: label_color.b,
                    a: if is_selected { 0.88 } else { 0.72 },
                })
                .border_1()
                .border_color(Rgba {
                    r: label_color.r,
                    g: label_color.g,
                    b: label_color.b,
                    a: 1.0,
                })
                .opacity(if layer.visible { 1.0 } else { 0.35 })
                .items_center()
                .justify_between()
                .child(
                    // Left Trim Handle (In-point) — drag to trim
                    div()
                        .id(SharedString::from(format!("track_trim_in_{}", layer.id)))
                        .test_support()
                        .w(px(6.))
                        .h_full()
                        .cursor_col_resize()
                        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                            let mx = event.position.x / px(1.0);
                            p_drag_tin.update(cx, |this, cx| {
                                this.drag_action = Some(TimelineDragAction::TrimIn {
                                    layer_id: lid_drag_tin.clone(),
                                    initial_mouse_x: mx,
                                    initial_in_frame: layer_in_frame,
                                    initial_out_frame: layer_out_frame,
                                });
                                this.drag_last_x = mx;
                                cx.notify();
                            });
                            // Trim gesture start: one undo step.
                            s_drag_tin.update(cx, |s, cx| {
                                s.checkpoint();
                                s.preview_fast = true;
                                cx.notify();
                            });
                        }),
                )
                .child(
                    // Center Body — drag to slip/move the layer strip
                    h_flex()
                        .id(SharedString::from(format!("track_slip_{}", layer.id)))
                        .test_support()
                        .flex_1()
                        .h_full()
                        .cursor_grab()
                        .overflow_hidden()
                        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                            let mx = event.position.x / px(1.0);
                            // Select the layer and start dragging
                            span_state.update(cx, |s, cx| {
                                s.select_layer(Some(lid_span.clone()));
                                cx.notify();
                            });
                            p_drag_slip.update(cx, |this, cx| {
                                this.drag_action = Some(TimelineDragAction::SlipLayer {
                                    layer_id: lid_drag_slip.clone(),
                                    initial_mouse_x: mx,
                                    initial_in_frame: layer_in_frame,
                                    initial_out_frame: layer_out_frame,
                                });
                                this.drag_last_x = mx;
                                cx.notify();
                            });
                            // Slip gesture start: one undo step.
                            s_drag_slip.update(cx, |s, cx| {
                                s.checkpoint();
                                s.preview_fast = true;
                                cx.notify();
                            });
                        })
                        .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                            let pos = event.position;
                            p_layer_rclick.update(cx, |this, cx| {
                                this.open_context_menu(
                                    ContextMenuTarget::Layer(lid_rclick.clone()),
                                    pos,
                                );
                                cx.notify();
                            });
                        })
                        .children(audio_waveform),
                )
                .child(
                    // Right Trim Handle (Out-point) — drag to trim
                    div()
                        .id(SharedString::from(format!("track_trim_out_{}", layer.id)))
                        .test_support()
                        .w(px(6.))
                        .h_full()
                        .cursor_col_resize()
                        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                            let mx = event.position.x / px(1.0);
                            p_drag_tout.update(cx, |this, cx| {
                                this.drag_action = Some(TimelineDragAction::TrimOut {
                                    layer_id: lid_drag_tout.clone(),
                                    initial_mouse_x: mx,
                                    initial_in_frame: layer_in_frame,
                                    initial_out_frame: layer_out_frame,
                                });
                                this.drag_last_x = mx;
                                cx.notify();
                            });
                            // Trim gesture start: one undo step.
                            s_drag_tout.update(cx, |s, cx| {
                                s.checkpoint();
                                s.preview_fast = true;
                                cx.notify();
                            });
                        }),
                ),
        );
    // Keyframe markers on the layer bar: only keyframes inside the layer
    // span, clustered by screen-space closeness (~1.2% of the visible span)
    // so dense animation reads as distinct markers instead of a wall of
    // diamonds (After Effects-style summary).
    let marker_gap_s = visible_duration.max(0.001) * 0.012;
    let in_s = layer.in_point.seconds();
    let out_s = layer.out_point.seconds();
    let mut bar_kf_times: Vec<f64> = Vec::new();
    for &kf_t in &layer_kf_times {
        if kf_t < in_s - marker_gap_s || kf_t > out_s + marker_gap_s {
            continue;
        }
        if bar_kf_times
            .last()
            .is_none_or(|prev| kf_t - prev >= marker_gap_s)
        {
            bar_kf_times.push(kf_t);
        }
    }
    for kf_t in bar_kf_times {
        let kf_pct = (((kf_t - t_start) / visible_duration.max(0.001)) * 100.0) as f32;
        if (-2.0..=102.0).contains(&kf_pct) {
            track_col = track_col.child(
                div()
                    .id(SharedString::from(format!(
                        "tl_layer_kf_{}_{}",
                        layer.id,
                        (kf_t * 1000.0).round() as i64
                    )))
                    .test_support()
                    .absolute()
                    .top(px(6.))
                    .left(relative(kf_pct / 100.0))
                    .ml(px(-5.))
                    .w(px(10.))
                    .h(px(14.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_bold()
                    .text_color(ae::amber())
                    .child("◆"),
            );
        }
    }

    let track_col = track_col.child(
        // Playhead line across track
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(1.))
            .bg(ae::accent_playhead())
            .left(relative(playhead_percent / 100.0)),
    );

    let main_row = h_flex()
        .h(px(26.))
        .border_b_1()
        .border_color(cx.theme().border)
        .items_center()
        .child(left_col)
        .child(track_col);

    rows.push(main_row);

    // --- 2. Twirled-Down Hierarchy ---
    if is_layer_exp {
        // Group: Transform
        let trans_key = format!("{}:transform", layer.id);
        let is_trans_exp = panel.expanded_groups.contains(&trans_key);
        let p_trans = panel_entity.clone();
        let tkey_click = trans_key.clone();

        let trans_header_left = h_flex()
            .w(px(380.))
            .h(px(24.))
            .pl_6()
            .pr_2()
            .border_r_1()
            .border_color(cx.theme().border)
            .items_center()
            .gap_1p5()
            .bg(cx.theme().secondary.opacity(0.4))
            .text_xs()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                p_trans.update(cx, |this, cx| {
                    this.toggle_group_expanded(&tkey_click);
                    cx.notify();
                });
            })
            .child(div().w(px(10.)).child(if is_trans_exp { "▾" } else { "▸" }))
            .child(icon_box(IconName::Move))
            .child("Transform");

        let trans_header_lane = div()
            .flex_1()
            .h(px(24.))
            .relative()
            .bg(cx.theme().secondary.opacity(0.2))
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.2))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(px(1.))
                    .bg(ae::accent_playhead())
                    .left(relative(playhead_percent / 100.0)),
            );

        rows.push(
            h_flex()
                .h(px(24.))
                .border_b_1()
                .border_color(cx.theme().border)
                .items_center()
                .child(trans_header_left)
                .child(trans_header_lane),
        );

        if is_trans_exp {
            // 1. Anchor Point
            let ap = layer.transform.anchor_point.evaluate_at(&current_tc);
            let ap_anim = layer.transform.anchor_point.is_animated();
            let ap_has_kf = layer.transform.anchor_point.has_keyframe_at(&current_tc);
            let ap_prev = layer
                .transform
                .anchor_point
                .previous_keyframe_time(&current_tc)
                .is_some();
            let ap_next = layer
                .transform
                .anchor_point
                .next_keyframe_time(&current_tc)
                .is_some();
            let ap_times: Vec<f64> = layer
                .transform
                .anchor_point
                .keyframes()
                .iter()
                .map(|k| k.time_seconds())
                .collect();

            let p_prop_ap = panel_entity.clone();
            let lid_prop_ap = layer.id.clone();
            let ap_left = h_flex()
                .w(px(380.))
                .h(px(24.))
                .pl(px(32.))
                .pr_2()
                .border_r_1()
                .border_color(cx.theme().border)
                .items_center()
                .justify_between()
                .text_xs()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                    let pos = event.position;
                    p_prop_ap.update(cx, |this, cx| {
                        this.open_context_menu(
                            ContextMenuTarget::Property {
                                layer_id: lid_prop_ap.clone(),
                                prop_path: "transform.anchor_point",
                            },
                            pos,
                        );
                        cx.notify();
                    });
                })
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(timeline_stopwatch_nav(TimelineStopwatchNavArgs {
                            state: &panel.state,
                            layer_id: &layer.id,
                            prop_path: "transform.anchor_point",
                            is_animated: ap_anim,
                            has_kf_at_playhead: ap_has_kf,
                            has_prev_kf: ap_prev,
                            has_next_kf: ap_next,
                            cx,
                        }))
                        .child(
                            div()
                                .w(px(80.))
                                .text_color(cx.theme().foreground)
                                .child("Anchor Point"),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1p5()
                        .child(timeline_scrub(TimelineScrubArgs {
                            id: (SharedString::from(format!("tl_scrub_{}_anchor_x", layer.id)))
                                .into(),
                            label: "X",
                            val_str: format!("{:.0}", ap.x),
                            layer_id: layer.id.clone(),
                            value_key: "anchor_x".to_string(),
                            drag_factor: 1.0,
                            wheel_step: 1.0,
                            state: &panel.state,
                            panel_entity,
                            cx,
                        }))
                        .child(timeline_scrub(TimelineScrubArgs {
                            id: (SharedString::from(format!("tl_scrub_{}_anchor_y", layer.id)))
                                .into(),
                            label: "Y",
                            val_str: format!("{:.0}", ap.y),
                            layer_id: layer.id.clone(),
                            value_key: "anchor_y".to_string(),
                            drag_factor: 1.0,
                            wheel_step: 1.0,
                            state: &panel.state,
                            panel_entity,
                            cx,
                        })),
                );
            let ap_lane = timeline_keyframe_lane(TimelineKeyframeLaneArgs {
                layer_id: &layer.id,
                prop_path: "transform.anchor_point",
                keyframe_times: &ap_times,
                visible_span: (t_start, visible_duration),
                current_time_secs,
                fps,
                playhead_percent,
                panel_entity,
                _state: &panel.state,
                sel_keys: &panel.graph_sel_keys,
                tl_marquee: panel.tl_marquee.clone(),
                tl_geom: (panel.tl_lane_x, panel.tl_lane_w),
                cx,
            });
            rows.push(
                h_flex()
                    .h(px(24.))
                    .items_center()
                    .child(ap_left)
                    .child(ap_lane),
            );

            // 2. Position
            let pos = layer.transform.position.evaluate_at(&current_tc);
            let pos_anim = layer.transform.position.is_animated();
            let pos_has_kf = layer.transform.position.has_keyframe_at(&current_tc);
            let pos_prev = layer
                .transform
                .position
                .previous_keyframe_time(&current_tc)
                .is_some();
            let pos_next = layer
                .transform
                .position
                .next_keyframe_time(&current_tc)
                .is_some();
            let pos_times: Vec<f64> = layer
                .transform
                .position
                .keyframes()
                .iter()
                .map(|k| k.time_seconds())
                .collect();

            let p_prop_pos = panel_entity.clone();
            let lid_prop_pos = layer.id.clone();
            let pos_left = h_flex()
                .w(px(380.))
                .h(px(24.))
                .pl(px(32.))
                .pr_2()
                .border_r_1()
                .border_color(cx.theme().border)
                .items_center()
                .justify_between()
                .text_xs()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                    let pos = event.position;
                    p_prop_pos.update(cx, |this, cx| {
                        this.open_context_menu(
                            ContextMenuTarget::Property {
                                layer_id: lid_prop_pos.clone(),
                                prop_path: "transform.position",
                            },
                            pos,
                        );
                        cx.notify();
                    });
                })
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(timeline_stopwatch_nav(TimelineStopwatchNavArgs {
                            state: &panel.state,
                            layer_id: &layer.id,
                            prop_path: "transform.position",
                            is_animated: pos_anim,
                            has_kf_at_playhead: pos_has_kf,
                            has_prev_kf: pos_prev,
                            has_next_kf: pos_next,
                            cx,
                        }))
                        .child(
                            div()
                                .w(px(80.))
                                .text_color(cx.theme().foreground)
                                .child("Position"),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1p5()
                        .child(timeline_scrub(TimelineScrubArgs {
                            id: (SharedString::from(format!("tl_scrub_{}_pos_x", layer.id))).into(),
                            label: "X",
                            val_str: format!("{:.0}", pos.x),
                            layer_id: layer.id.clone(),
                            value_key: "pos_x".to_string(),
                            drag_factor: 1.0,
                            wheel_step: 1.0,
                            state: &panel.state,
                            panel_entity,
                            cx,
                        }))
                        .child(timeline_scrub(TimelineScrubArgs {
                            id: (SharedString::from(format!("tl_scrub_{}_pos_y", layer.id))).into(),
                            label: "Y",
                            val_str: format!("{:.0}", pos.y),
                            layer_id: layer.id.clone(),
                            value_key: "pos_y".to_string(),
                            drag_factor: 1.0,
                            wheel_step: 1.0,
                            state: &panel.state,
                            panel_entity,
                            cx,
                        })),
                );
            let pos_lane = timeline_keyframe_lane(TimelineKeyframeLaneArgs {
                layer_id: &layer.id,
                prop_path: "transform.position",
                keyframe_times: &pos_times,
                visible_span: (t_start, visible_duration),
                current_time_secs,
                fps,
                playhead_percent,
                panel_entity,
                _state: &panel.state,
                sel_keys: &panel.graph_sel_keys,
                tl_marquee: panel.tl_marquee.clone(),
                tl_geom: (panel.tl_lane_x, panel.tl_lane_w),
                cx,
            });
            rows.push(
                h_flex()
                    .h(px(24.))
                    .items_center()
                    .child(pos_left)
                    .child(pos_lane),
            );

            // 3. Scale
            let sc = layer.transform.scale.evaluate_at(&current_tc);
            let sc_anim = layer.transform.scale.is_animated();
            let sc_has_kf = layer.transform.scale.has_keyframe_at(&current_tc);
            let sc_prev = layer
                .transform
                .scale
                .previous_keyframe_time(&current_tc)
                .is_some();
            let sc_next = layer
                .transform
                .scale
                .next_keyframe_time(&current_tc)
                .is_some();
            let sc_times: Vec<f64> = layer
                .transform
                .scale
                .keyframes()
                .iter()
                .map(|k| k.time_seconds())
                .collect();

            let p_prop_sc = panel_entity.clone();
            let lid_prop_sc = layer.id.clone();
            let sc_left = h_flex()
                .w(px(380.))
                .h(px(24.))
                .pl(px(32.))
                .pr_2()
                .border_r_1()
                .border_color(cx.theme().border)
                .items_center()
                .justify_between()
                .text_xs()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                    let pos = event.position;
                    p_prop_sc.update(cx, |this, cx| {
                        this.open_context_menu(
                            ContextMenuTarget::Property {
                                layer_id: lid_prop_sc.clone(),
                                prop_path: "transform.scale",
                            },
                            pos,
                        );
                        cx.notify();
                    });
                })
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(timeline_stopwatch_nav(TimelineStopwatchNavArgs {
                            state: &panel.state,
                            layer_id: &layer.id,
                            prop_path: "transform.scale",
                            is_animated: sc_anim,
                            has_kf_at_playhead: sc_has_kf,
                            has_prev_kf: sc_prev,
                            has_next_kf: sc_next,
                            cx,
                        }))
                        .child(
                            div()
                                .w(px(80.))
                                .text_color(cx.theme().foreground)
                                .child("Scale"),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1p5()
                        .child(timeline_scrub(TimelineScrubArgs {
                            id: (SharedString::from(format!("tl_scrub_{}_scale_x", layer.id)))
                                .into(),
                            label: "X",
                            val_str: format!("{:.0}%", sc.x),
                            layer_id: layer.id.clone(),
                            value_key: "scale_x".to_string(),
                            drag_factor: 0.5,
                            wheel_step: 1.0,
                            state: &panel.state,
                            panel_entity,
                            cx,
                        }))
                        .child(timeline_scrub(TimelineScrubArgs {
                            id: (SharedString::from(format!("tl_scrub_{}_scale_y", layer.id)))
                                .into(),
                            label: "Y",
                            val_str: format!("{:.0}%", sc.y),
                            layer_id: layer.id.clone(),
                            value_key: "scale_y".to_string(),
                            drag_factor: 0.5,
                            wheel_step: 1.0,
                            state: &panel.state,
                            panel_entity,
                            cx,
                        })),
                );
            let sc_lane = timeline_keyframe_lane(TimelineKeyframeLaneArgs {
                layer_id: &layer.id,
                prop_path: "transform.scale",
                keyframe_times: &sc_times,
                visible_span: (t_start, visible_duration),
                current_time_secs,
                fps,
                playhead_percent,
                panel_entity,
                _state: &panel.state,
                sel_keys: &panel.graph_sel_keys,
                tl_marquee: panel.tl_marquee.clone(),
                tl_geom: (panel.tl_lane_x, panel.tl_lane_w),
                cx,
            });
            rows.push(
                h_flex()
                    .h(px(24.))
                    .items_center()
                    .child(sc_left)
                    .child(sc_lane),
            );

            // 4. Rotation
            let rot = layer.transform.rotation.evaluate_at(&current_tc);
            let rot_anim = layer.transform.rotation.is_animated();
            let rot_has_kf = layer.transform.rotation.has_keyframe_at(&current_tc);
            let rot_prev = layer
                .transform
                .rotation
                .previous_keyframe_time(&current_tc)
                .is_some();
            let rot_next = layer
                .transform
                .rotation
                .next_keyframe_time(&current_tc)
                .is_some();
            let rot_times: Vec<f64> = layer
                .transform
                .rotation
                .keyframes()
                .iter()
                .map(|k| k.time_seconds())
                .collect();

            let p_prop_rot = panel_entity.clone();
            let lid_prop_rot = layer.id.clone();
            let rot_left = h_flex()
                .w(px(380.))
                .h(px(24.))
                .pl(px(32.))
                .pr_2()
                .border_r_1()
                .border_color(cx.theme().border)
                .items_center()
                .justify_between()
                .text_xs()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                    let pos = event.position;
                    p_prop_rot.update(cx, |this, cx| {
                        this.open_context_menu(
                            ContextMenuTarget::Property {
                                layer_id: lid_prop_rot.clone(),
                                prop_path: "transform.rotation",
                            },
                            pos,
                        );
                        cx.notify();
                    });
                })
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(timeline_stopwatch_nav(TimelineStopwatchNavArgs {
                            state: &panel.state,
                            layer_id: &layer.id,
                            prop_path: "transform.rotation",
                            is_animated: rot_anim,
                            has_kf_at_playhead: rot_has_kf,
                            has_prev_kf: rot_prev,
                            has_next_kf: rot_next,
                            cx,
                        }))
                        .child(
                            div()
                                .w(px(80.))
                                .text_color(cx.theme().foreground)
                                .child("Rotation"),
                        ),
                )
                .child(timeline_scrub(TimelineScrubArgs {
                    id: (SharedString::from(format!("tl_scrub_{}_rotation", layer.id))).into(),
                    label: "Angle",
                    val_str: format!("{:.1}°", rot),
                    layer_id: layer.id.clone(),
                    value_key: "rotation".to_string(),
                    drag_factor: 0.25,
                    wheel_step: 1.0,
                    state: &panel.state,
                    panel_entity,
                    cx,
                }));
            let rot_lane = timeline_keyframe_lane(TimelineKeyframeLaneArgs {
                layer_id: &layer.id,
                prop_path: "transform.rotation",
                keyframe_times: &rot_times,
                visible_span: (t_start, visible_duration),
                current_time_secs,
                fps,
                playhead_percent,
                panel_entity,
                _state: &panel.state,
                sel_keys: &panel.graph_sel_keys,
                tl_marquee: panel.tl_marquee.clone(),
                tl_geom: (panel.tl_lane_x, panel.tl_lane_w),
                cx,
            });
            rows.push(
                h_flex()
                    .h(px(24.))
                    .items_center()
                    .child(rot_left)
                    .child(rot_lane),
            );

            // 5. Opacity
            let op = layer.opacity.evaluate_at(&current_tc);
            let op_anim = layer.opacity.is_animated();
            let op_has_kf = layer.opacity.has_keyframe_at(&current_tc);
            let op_prev = layer.opacity.previous_keyframe_time(&current_tc).is_some();
            let op_next = layer.opacity.next_keyframe_time(&current_tc).is_some();
            let op_times: Vec<f64> = layer
                .opacity
                .keyframes()
                .iter()
                .map(|k| k.time_seconds())
                .collect();

            let p_prop_op = panel_entity.clone();
            let lid_prop_op = layer.id.clone();
            let op_left = h_flex()
                .w(px(380.))
                .h(px(24.))
                .pl(px(32.))
                .pr_2()
                .border_r_1()
                .border_color(cx.theme().border)
                .items_center()
                .justify_between()
                .text_xs()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                    let pos = event.position;
                    p_prop_op.update(cx, |this, cx| {
                        this.open_context_menu(
                            ContextMenuTarget::Property {
                                layer_id: lid_prop_op.clone(),
                                prop_path: "opacity",
                            },
                            pos,
                        );
                        cx.notify();
                    });
                })
                .child(
                    h_flex()
                        .gap_1()
                        .items_center()
                        .child(timeline_stopwatch_nav(TimelineStopwatchNavArgs {
                            state: &panel.state,
                            layer_id: &layer.id,
                            prop_path: "opacity",
                            is_animated: op_anim,
                            has_kf_at_playhead: op_has_kf,
                            has_prev_kf: op_prev,
                            has_next_kf: op_next,
                            cx,
                        }))
                        .child(
                            div()
                                .w(px(80.))
                                .text_color(cx.theme().foreground)
                                .child("Opacity"),
                        ),
                )
                .child(timeline_scrub(TimelineScrubArgs {
                    id: (SharedString::from(format!("tl_scrub_{}_opacity", layer.id))).into(),
                    label: "Op",
                    val_str: format!("{:.0}%", op),
                    layer_id: layer.id.clone(),
                    value_key: "opacity".to_string(),
                    drag_factor: 0.25,
                    wheel_step: 1.0,
                    state: &panel.state,
                    panel_entity,
                    cx,
                }));
            let op_lane = timeline_keyframe_lane(TimelineKeyframeLaneArgs {
                layer_id: &layer.id,
                prop_path: "opacity",
                keyframe_times: &op_times,
                visible_span: (t_start, visible_duration),
                current_time_secs,
                fps,
                playhead_percent,
                panel_entity,
                _state: &panel.state,
                sel_keys: &panel.graph_sel_keys,
                tl_marquee: panel.tl_marquee.clone(),
                tl_geom: (panel.tl_lane_x, panel.tl_lane_w),
                cx,
            });
            rows.push(
                h_flex()
                    .h(px(24.))
                    .items_center()
                    .child(op_left)
                    .child(op_lane),
            );
        }

        // Group: Effects
        if !layer.effects.is_empty() {
            let fx_grp_key = format!("{}:effects", layer.id);
            let is_fx_grp_exp = panel.expanded_groups.contains(&fx_grp_key);
            let p_fx_grp = panel_entity.clone();
            let fx_grp_click = fx_grp_key.clone();

            let fx_header_left = h_flex()
                .w(px(380.))
                .h(px(24.))
                .pl_6()
                .pr_2()
                .border_r_1()
                .border_color(cx.theme().border)
                .items_center()
                .justify_between()
                .bg(cx.theme().secondary.opacity(0.4))
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    p_fx_grp.update(cx, |this, cx| {
                        this.toggle_group_expanded(&fx_grp_click);
                        cx.notify();
                    });
                })
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(
                            div()
                                .w(px(10.))
                                .child(if is_fx_grp_exp { "▾" } else { "▸" }),
                        )
                        .child(icon_box(IconName::SlidersHorizontal))
                        .child(format!("Effects ({})", layer.effects.len())),
                );

            let fx_header_lane = div()
                .flex_1()
                .h(px(24.))
                .relative()
                .bg(cx.theme().secondary.opacity(0.2))
                .border_b_1()
                .border_color(cx.theme().border.opacity(0.2))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .w(px(1.))
                        .bg(ae::danger())
                        .left(relative(playhead_percent / 100.0)),
                );

            rows.push(
                h_flex()
                    .h(px(24.))
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .items_center()
                    .child(fx_header_left)
                    .child(fx_header_lane),
            );

            if is_fx_grp_exp {
                for effect in &layer.effects {
                    let fx_item_key = format!("{}:effect:{}", layer.id, effect.id);
                    let is_fx_item_exp = panel.expanded_groups.contains(&fx_item_key);
                    let p_fx_item = panel_entity.clone();
                    let fx_item_click = fx_item_key.clone();

                    let s_fx_toggle = panel.state.clone();
                    let s_fx_del = panel.state.clone();
                    let lid_fx1 = layer.id.clone();
                    let lid_fx2 = layer.id.clone();
                    let eid1 = effect.id.clone();
                    let eid2 = effect.id.clone();

                    let fx_item_left = h_flex()
                        .w(px(380.))
                        .h(px(24.))
                        .pl(px(32.))
                        .pr_2()
                        .border_r_1()
                        .border_color(cx.theme().border)
                        .items_center()
                        .justify_between()
                        .text_xs()
                        .bg(cx.theme().muted.opacity(0.3))
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .child(
                                    div()
                                        .cursor_pointer()
                                        .w(px(10.))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            move |_event, _window, cx| {
                                                p_fx_item.update(cx, |this, cx| {
                                                    this.toggle_group_expanded(&fx_item_click);
                                                    cx.notify();
                                                });
                                            },
                                        )
                                        .child(if is_fx_item_exp { "▾" } else { "▸" }),
                                )
                                .child(
                                    div()
                                        .cursor_pointer()
                                        .text_color(if effect.enabled {
                                            cx.theme().foreground
                                        } else {
                                            cx.theme().muted_foreground
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            move |_event, _window, cx| {
                                                s_fx_toggle.update(cx, |s, cx| {
                                                    let _ = s.toggle_layer_effect_enabled(
                                                        &lid_fx1, &eid1,
                                                    );
                                                    cx.notify();
                                                });
                                            },
                                        )
                                        .child(icon_box(if effect.enabled {
                                            IconName::Eye
                                        } else {
                                            IconName::EyeOff
                                        })),
                                )
                                .child(div().font_medium().child(effect.name.clone())),
                        )
                        .child(
                            // Trash Delete Effect button
                            div()
                                .cursor_pointer()
                                .p_0p5()
                                .rounded_sm()
                                .text_color(cx.theme().muted_foreground)
                                .hover(|s| s.bg(ae::danger()).text_color(ae::on_accent()))
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_fx_del.update(cx, |s, cx| {
                                        let _ = s.remove_layer_effect(&lid_fx2, &eid2);
                                        cx.notify();
                                    });
                                })
                                .child(icon_box(IconName::Trash)),
                        );

                    let p_fx_menu = panel_entity.clone();
                    let lid_fx_menu = layer.id.clone();
                    let eid_fx_menu = effect.id.clone();
                    let fx_item_left = fx_item_left.cursor_pointer().on_mouse_down(
                        MouseButton::Right,
                        move |event, _window, cx| {
                            let pos = event.position;
                            p_fx_menu.update(cx, |this, cx| {
                                this.open_context_menu(
                                    ContextMenuTarget::Effect {
                                        layer_id: lid_fx_menu.clone(),
                                        effect_id: eid_fx_menu.clone(),
                                    },
                                    pos,
                                );
                                cx.notify();
                            });
                        },
                    );

                    let fx_item_lane = div()
                        .flex_1()
                        .h(px(24.))
                        .relative()
                        .border_b_1()
                        .border_color(cx.theme().border.opacity(0.2))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .w(px(1.))
                                .bg(ae::accent_playhead())
                                .left(relative(playhead_percent / 100.0)),
                        );

                    rows.push(
                        h_flex()
                            .h(px(24.))
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .items_center()
                            .child(fx_item_left)
                            .child(fx_item_lane),
                    );

                    if is_fx_item_exp {
                        // Animatable parameters render from the
                        // effect's widget declarations (the same
                        // data as the Properties panel — no
                        // per-effect UI in the timeline either).
                        let mut param_entries: Vec<(String, String, f32, f32)> = Vec::new();
                        // Color/bool params get label + nav + lane rows (no numeric scrub).
                        let mut swatch_entries: Vec<(String, String, Vec<f64>)> = Vec::new();
                        for decl in effect.declarations() {
                            if !decl.is_scalar() {
                                let kf_times: Vec<f64> = effect
                                    .get_color_property(&decl.field)
                                    .map(|p| {
                                        p.keyframes().iter().map(|k| k.time_seconds()).collect()
                                    })
                                    .or_else(|| {
                                        effect.get_bool_property(&decl.field).map(|p| {
                                            p.keyframes().iter().map(|k| k.time_seconds()).collect()
                                        })
                                    })
                                    .unwrap_or_default();
                                swatch_entries.push((
                                    decl.field.clone(),
                                    decl.label.clone(),
                                    kf_times,
                                ));
                                continue;
                            }
                            if let Some(prop) = effect.get_param_property(&decl.field) {
                                param_entries.push((
                                    decl.field.clone(),
                                    decl.label.clone(),
                                    prop.evaluate_at(&current_tc),
                                    decl.meta.step,
                                ));
                            }
                        }

                        for (p_slug, p_label, p_val, p_step) in param_entries {
                            // Full effect path carries the effect id, so the
                            // stopwatch / diamond / prev-next nav resolve the
                            // exact keyframed property.
                            let fx_prop_path = format!("effect:{}:{p_slug}", effect.id);

                            let prop_ref = effect.get_param_property(&p_slug);
                            let is_anim = prop_ref.map(|p| p.is_animated()).unwrap_or(false);
                            let has_kf = prop_ref
                                .map(|p| p.has_keyframe_at(&current_tc))
                                .unwrap_or(false);
                            let prev_kf = prop_ref
                                .and_then(|p| p.previous_keyframe_time(&current_tc))
                                .is_some();
                            let next_kf = prop_ref
                                .and_then(|p| p.next_keyframe_time(&current_tc))
                                .is_some();
                            let kf_times: Vec<f64> = prop_ref
                                .map(|p| p.keyframes().iter().map(|k| k.time_seconds()).collect())
                                .unwrap_or_default();

                            let fx_key = format!("fx:{}:{}", effect.id, p_slug);
                            let fx_drag = (p_step * 0.25).max(0.05);

                            let param_left = h_flex()
                                .w(px(380.))
                                .h(px(24.))
                                .pl(px(44.))
                                .pr_2()
                                .border_r_1()
                                .border_color(cx.theme().border)
                                .items_center()
                                .justify_between()
                                .text_xs()
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(timeline_stopwatch_nav(TimelineStopwatchNavArgs {
                                            state: &panel.state,
                                            layer_id: &layer.id,
                                            prop_path: &fx_prop_path,
                                            is_animated: is_anim,
                                            has_kf_at_playhead: has_kf,
                                            has_prev_kf: prev_kf,
                                            has_next_kf: next_kf,
                                            cx,
                                        }))
                                        .child(
                                            div()
                                                .w(px(100.))
                                                .truncate()
                                                .text_color(cx.theme().foreground)
                                                .child(p_label),
                                        ),
                                )
                                .child(timeline_scrub(TimelineScrubArgs {
                                    id: (SharedString::from(format!(
                                        "tl_scrub_{}_{}_{}",
                                        layer.id, effect.id, p_slug
                                    )))
                                    .into(),
                                    label: "Val",
                                    val_str: format!("{:.1}", p_val),
                                    layer_id: layer.id.clone(),
                                    value_key: fx_key,
                                    drag_factor: fx_drag,
                                    wheel_step: p_step,
                                    state: &panel.state,
                                    panel_entity,
                                    cx,
                                }));

                            let param_lane = timeline_keyframe_lane(TimelineKeyframeLaneArgs {
                                layer_id: &layer.id,
                                prop_path: &fx_prop_path,
                                keyframe_times: &kf_times,
                                visible_span: (t_start, visible_duration),
                                current_time_secs,
                                fps,
                                playhead_percent,
                                panel_entity,
                                _state: &panel.state,
                                sel_keys: &panel.graph_sel_keys,
                                tl_marquee: panel.tl_marquee.clone(),
                                tl_geom: (panel.tl_lane_x, panel.tl_lane_w),
                                cx,
                            });

                            rows.push(
                                h_flex()
                                    .h(px(24.))
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .items_center()
                                    .child(param_left)
                                    .child(param_lane),
                            );
                        }

                        for (p_slug, p_label, kf_times) in swatch_entries {
                            let fx_prop_path = format!("effect:{}:{p_slug}", effect.id);

                            let is_anim = effect
                                .get_color_property(&p_slug)
                                .map(|p| p.is_animated())
                                .or_else(|| {
                                    effect.get_bool_property(&p_slug).map(|p| p.is_animated())
                                })
                                .unwrap_or(false);
                            let has_kf = effect
                                .get_color_property(&p_slug)
                                .map(|p| p.has_keyframe_at(&current_tc))
                                .or_else(|| {
                                    effect
                                        .get_bool_property(&p_slug)
                                        .map(|p| p.has_keyframe_at(&current_tc))
                                })
                                .unwrap_or(false);
                            let prev_kf = effect
                                .get_color_property(&p_slug)
                                .and_then(|p| p.previous_keyframe_time(&current_tc))
                                .or_else(|| {
                                    effect
                                        .get_bool_property(&p_slug)
                                        .and_then(|p| p.previous_keyframe_time(&current_tc))
                                })
                                .is_some();
                            let next_kf = effect
                                .get_color_property(&p_slug)
                                .and_then(|p| p.next_keyframe_time(&current_tc))
                                .or_else(|| {
                                    effect
                                        .get_bool_property(&p_slug)
                                        .and_then(|p| p.next_keyframe_time(&current_tc))
                                })
                                .is_some();

                            let swatch_left = h_flex()
                                .w(px(380.))
                                .h(px(24.))
                                .pl(px(44.))
                                .pr_2()
                                .border_r_1()
                                .border_color(cx.theme().border)
                                .items_center()
                                .text_xs()
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(timeline_stopwatch_nav(TimelineStopwatchNavArgs {
                                            state: &panel.state,
                                            layer_id: &layer.id,
                                            prop_path: &fx_prop_path,
                                            is_animated: is_anim,
                                            has_kf_at_playhead: has_kf,
                                            has_prev_kf: prev_kf,
                                            has_next_kf: next_kf,
                                            cx,
                                        }))
                                        .child(
                                            div()
                                                .w(px(100.))
                                                .truncate()
                                                .text_color(cx.theme().foreground)
                                                .child(p_label),
                                        ),
                                );

                            let swatch_lane = timeline_keyframe_lane(TimelineKeyframeLaneArgs {
                                layer_id: &layer.id,
                                prop_path: &fx_prop_path,
                                keyframe_times: &kf_times,
                                visible_span: (t_start, visible_duration),
                                current_time_secs,
                                fps,
                                playhead_percent,
                                panel_entity,
                                _state: &panel.state,
                                sel_keys: &panel.graph_sel_keys,
                                tl_marquee: panel.tl_marquee.clone(),
                                tl_geom: (panel.tl_lane_x, panel.tl_lane_w),
                                cx,
                            });

                            rows.push(
                                h_flex()
                                    .h(px(24.))
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .items_center()
                                    .child(swatch_left)
                                    .child(swatch_lane),
                            );
                        }
                    }
                }
            }
        }

        // Group: Masks (After Effects parity: Masks twirl-down with Mode, Invert, Feather, Opacity, Expansion)
        if !layer.masks.is_empty() {
            let masks_grp_key = format!("{}:masks", layer.id);
            let is_masks_grp_exp = panel.expanded_groups.contains(&masks_grp_key)
                || (is_selected
                    && (state.timeline_masks_reveal_all || state.timeline_masks_reveal_path));
            let p_masks_grp = panel_entity.clone();
            let masks_grp_click = masks_grp_key.clone();

            let masks_header_left = h_flex()
                .w(px(380.))
                .h(px(24.))
                .pl_6()
                .pr_2()
                .border_r_1()
                .border_color(cx.theme().border)
                .items_center()
                .justify_between()
                .bg(cx.theme().secondary.opacity(0.4))
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    p_masks_grp.update(cx, |this, cx| {
                        this.toggle_group_expanded(&masks_grp_click);
                        cx.notify();
                    });
                })
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(
                            div()
                                .w(px(10.))
                                .child(if is_masks_grp_exp { "▾" } else { "▸" }),
                        )
                        .child(icon_box(IconName::Scissors))
                        .child(format!("Masks ({})", layer.masks.len())),
                );

            let masks_header_lane = div()
                .flex_1()
                .h(px(24.))
                .relative()
                .bg(cx.theme().secondary.opacity(0.2))
                .border_b_1()
                .border_color(cx.theme().border.opacity(0.2))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .w(px(1.))
                        .bg(ae::accent_playhead())
                        .left(relative(playhead_percent / 100.0)),
                );

            rows.push(
                h_flex()
                    .h(px(24.))
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .items_center()
                    .child(masks_header_left)
                    .child(masks_header_lane),
            );

            if is_masks_grp_exp {
                for mask in &layer.masks {
                    let mask_item_key = format!("{}:mask:{}", layer.id, mask.id);
                    let is_mask_item_exp = panel.expanded_groups.contains(&mask_item_key)
                        || (is_selected
                            && (state.timeline_masks_reveal_all
                                || state.timeline_masks_reveal_path));
                    let p_m_item = panel_entity.clone();
                    let m_item_click = mask_item_key.clone();
                    let s_inv = panel.state.clone();
                    let s_del = panel.state.clone();
                    let s_lock = panel.state.clone();
                    let mid_inv = mask.id.clone();
                    let mid_del = mask.id.clone();
                    let mid_lock = mask.id.clone();
                    let m_mode = mask.mode;
                    let m_inv = mask.invert;
                    let m_locked = mask.locked;

                    let is_active_mask = state
                        .active_mask_edit
                        .as_ref()
                        .map(|(l, m)| l == &layer.id && m == &mask.id)
                        .unwrap_or(false);
                    let p_mask_ctx = p_m_item.clone();
                    let lid_ctx = layer.id.clone();
                    let mid_ctx = mask.id.clone();

                    let mask_item_left = h_flex()
                        .w(px(380.))
                        .h(px(24.))
                        .pl(px(32.))
                        .pr_2()
                        .border_r_1()
                        .border_color(cx.theme().border)
                        .items_center()
                        .justify_between()
                        .bg(if is_active_mask {
                            cx.theme().accent.opacity(0.15)
                        } else {
                            cx.theme().secondary.opacity(0.25)
                        })
                        .text_xs()
                        .overflow_hidden()
                        .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                            let pos = event.position;
                            let (l, m) = (lid_ctx.clone(), mid_ctx.clone());
                            p_mask_ctx.update(cx, |this, cx| {
                                this.open_context_menu(
                                    ContextMenuTarget::Mask {
                                        layer_id: l,
                                        mask_id: m,
                                    },
                                    pos,
                                );
                                cx.notify();
                            });
                        })
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .child(
                                    div()
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            move |_event, _window, cx| {
                                                p_m_item.update(cx, |this, cx| {
                                                    this.toggle_group_expanded(&m_item_click);
                                                    cx.notify();
                                                });
                                            },
                                        )
                                        .child(div().w(px(10.)).child(if is_mask_item_exp {
                                            "▾"
                                        } else {
                                            "▸"
                                        })),
                                )
                                .child(div().w(px(10.)).h(px(10.)).rounded_xs().bg(ae::haze()))
                                .child(
                                    div()
                                        .cursor_pointer()
                                        .font_medium()
                                        .max_w(px(90.))
                                        .truncate()
                                        .text_color(if is_active_mask {
                                            cx.theme().accent
                                        } else {
                                            cx.theme().foreground
                                        })
                                        .on_mouse_down(MouseButton::Left, {
                                            let lid = layer.id.clone();
                                            let mid = mask.id.clone();
                                            let s_sel = s_inv.clone();
                                            move |_event, _window, cx| {
                                                let (l, m) = (lid.clone(), mid.clone());
                                                s_sel.update(cx, |s, cx| {
                                                    s.select_layer(Some(l.clone()));
                                                    s.set_active_mask_edit(Some((l, m)));
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .child(mask.name.clone()),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "tl_mask_mode_{}_{}",
                                            layer.id, mask.id
                                        )))
                                        .test_support()
                                        .w(px(88.))
                                        .overflow_hidden()
                                        .child({
                                            let key =
                                                format!("tl_maskmode_{}_{}", layer.id, mask.id);
                                            if let Some(cb) = panel.tl_combos.get(&key) {
                                                Combobox::new(cb)
                                                    .menu_width(px(260.))
                                                    .xsmall()
                                                    .into_any_element()
                                            } else {
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(m_mode.label())
                                                    .into_any_element()
                                            }
                                        }),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "tl_mask_inv_{}_{}",
                                            layer.id, mask.id
                                        )))
                                        .test_support()
                                        .cursor_pointer()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(if m_inv {
                                            cx.theme().accent
                                        } else {
                                            cx.theme().muted
                                        })
                                        .text_color(if m_inv {
                                            cx.theme().accent_foreground
                                        } else {
                                            cx.theme().muted_foreground
                                        })
                                        .text_xs()
                                        .on_mouse_down(MouseButton::Left, {
                                            let lid = layer.id.clone();
                                            move |_event, _window, cx| {
                                                let (l, m) = (lid.clone(), mid_inv.clone());
                                                s_inv.update(cx, |s, cx| {
                                                    let _ = s.toggle_mask_invert(&l, &m);
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .child("Inv"),
                                )
                                .child(
                                    div()
                                        .cursor_pointer()
                                        .px_1()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(if m_locked {
                                            ae::mist().opacity(0.3)
                                        } else {
                                            Rgba::from(cx.theme().muted)
                                        })
                                        .text_color(if m_locked {
                                            ae::mist()
                                        } else {
                                            Rgba::from(cx.theme().muted_foreground)
                                        })
                                        .text_xs()
                                        .on_mouse_down(MouseButton::Left, {
                                            let lid = layer.id.clone();
                                            move |_event, _window, cx| {
                                                let (l, m) = (lid.clone(), mid_lock.clone());
                                                s_lock.update(cx, |s, cx| {
                                                    let _ = s.toggle_mask_lock(&l, &m);
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .child(if m_locked { "🔒" } else { "🔓" }),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "tl_mask_delete_{}_{}",
                                            layer.id, mask.id
                                        )))
                                        .test_support()
                                        .cursor_pointer()
                                        .w(px(16.))
                                        .h(px(16.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_sm()
                                        .hover(|s| {
                                            s.bg(ae::danger().opacity(0.2)).text_color(ae::danger())
                                        })
                                        .text_color(cx.theme().muted_foreground)
                                        .text_xs()
                                        .on_mouse_down(MouseButton::Left, {
                                            let lid = layer.id.clone();
                                            move |_event, _window, cx| {
                                                let (l, m) = (lid.clone(), mid_del.clone());
                                                s_del.update(cx, |s, cx| {
                                                    let _ = s.delete_mask(&l, &m);
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .child(icon_box(IconName::Trash)),
                                ),
                        );

                    let mask_item_lane = div()
                        .flex_1()
                        .h(px(24.))
                        .relative()
                        .border_b_1()
                        .border_color(cx.theme().border.opacity(0.2))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .w(px(1.))
                                .bg(ae::accent_playhead())
                                .left(relative(playhead_percent / 100.0)),
                        );

                    rows.push(
                        h_flex()
                            .h(px(24.))
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .items_center()
                            .child(mask_item_left)
                            .child(mask_item_lane),
                    );

                    if is_mask_item_exp {
                        // 1. Mask Path property row
                        let path_prop_path = format!("mask:{}:path", mask.id);
                        let is_path_anim = mask.path.is_animated();
                        let path_has_kf = mask.path.has_keyframe_at(&current_tc);
                        let path_prev = mask.path.previous_keyframe_time(&current_tc).is_some();
                        let path_next = mask.path.next_keyframe_time(&current_tc).is_some();
                        let path_kf_times: Vec<f64> = mask
                            .path
                            .keyframes()
                            .iter()
                            .map(|k| k.time_seconds())
                            .collect();

                        let path_left = h_flex()
                            .w(px(380.))
                            .h(px(24.))
                            .pl(px(44.))
                            .pr_2()
                            .border_r_1()
                            .border_color(cx.theme().border)
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .child(timeline_stopwatch_nav(TimelineStopwatchNavArgs {
                                        state: &panel.state,
                                        layer_id: &layer.id,
                                        prop_path: &path_prop_path,
                                        is_animated: is_path_anim,
                                        has_kf_at_playhead: path_has_kf,
                                        has_prev_kf: path_prev,
                                        has_next_kf: path_next,
                                        cx,
                                    }))
                                    .child(
                                        div()
                                            .w(px(100.))
                                            .text_color(cx.theme().foreground)
                                            .child("Mask Path"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!(
                                        "{} pts{}",
                                        mask.path.value.points.len(),
                                        if mask.path.value.closed {
                                            " (closed)"
                                        } else {
                                            ""
                                        }
                                    )),
                            );

                        let path_lane = timeline_keyframe_lane(TimelineKeyframeLaneArgs {
                            layer_id: &layer.id,
                            prop_path: &path_prop_path,
                            keyframe_times: &path_kf_times,
                            visible_span: (t_start, visible_duration),
                            current_time_secs,
                            fps,
                            playhead_percent,
                            panel_entity,
                            _state: &panel.state,
                            sel_keys: &panel.graph_sel_keys,
                            tl_marquee: panel.tl_marquee.clone(),
                            tl_geom: (panel.tl_lane_x, panel.tl_lane_w),
                            cx,
                        });

                        rows.push(
                            h_flex()
                                .h(px(24.))
                                .border_b_1()
                                .border_color(cx.theme().border)
                                .items_center()
                                .child(path_left)
                                .child(path_lane),
                        );

                        let show_sub_props =
                            state.timeline_masks_reveal_all || !state.timeline_masks_reveal_path;
                        if show_sub_props {
                            // 2. Mask Feather
                            let feather_val = mask.feather.evaluate_at(&current_tc);
                            let f_anim = mask.feather.is_animated();
                            let f_has_kf = mask.feather.has_keyframe_at(&current_tc);
                            let f_prev = mask.feather.previous_keyframe_time(&current_tc).is_some();
                            let f_next = mask.feather.next_keyframe_time(&current_tc).is_some();
                            let f_kf_times: Vec<f64> = mask
                                .feather
                                .keyframes()
                                .iter()
                                .map(|k| k.time_seconds())
                                .collect();
                            let f_prop_path = format!("mask:{}:feather", mask.id);
                            let f_key = format!("mask:{}:feather", mask.id);

                            let feather_left = h_flex()
                                .w(px(380.))
                                .h(px(24.))
                                .pl(px(44.))
                                .pr_2()
                                .border_r_1()
                                .border_color(cx.theme().border)
                                .items_center()
                                .justify_between()
                                .text_xs()
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(timeline_stopwatch_nav(TimelineStopwatchNavArgs {
                                            state: &panel.state,
                                            layer_id: &layer.id,
                                            prop_path: &f_prop_path,
                                            is_animated: f_anim,
                                            has_kf_at_playhead: f_has_kf,
                                            has_prev_kf: f_prev,
                                            has_next_kf: f_next,
                                            cx,
                                        }))
                                        .child(
                                            div()
                                                .w(px(100.))
                                                .text_color(cx.theme().foreground)
                                                .child("Mask Feather"),
                                        ),
                                )
                                .child(timeline_scrub(TimelineScrubArgs {
                                    id: (SharedString::from(format!(
                                        "tl_scrub_{}_{}_feather",
                                        layer.id, mask.id
                                    )))
                                    .into(),
                                    label: "px",
                                    val_str: format!("{:.1}", feather_val),
                                    layer_id: layer.id.clone(),
                                    value_key: f_key,
                                    drag_factor: 0.5,
                                    wheel_step: 1.0,
                                    state: &panel.state,
                                    panel_entity,
                                    cx,
                                }));
                            let feather_lane = timeline_keyframe_lane(TimelineKeyframeLaneArgs {
                                layer_id: &layer.id,
                                prop_path: &f_prop_path,
                                keyframe_times: &f_kf_times,
                                visible_span: (t_start, visible_duration),
                                current_time_secs,
                                fps,
                                playhead_percent,
                                panel_entity,
                                _state: &panel.state,
                                sel_keys: &panel.graph_sel_keys,
                                tl_marquee: panel.tl_marquee.clone(),
                                tl_geom: (panel.tl_lane_x, panel.tl_lane_w),
                                cx,
                            });

                            rows.push(
                                h_flex()
                                    .h(px(24.))
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .items_center()
                                    .child(feather_left)
                                    .child(feather_lane),
                            );

                            // 3. Mask Opacity
                            let opacity_val = mask.opacity.evaluate_at(&current_tc);
                            let o_anim = mask.opacity.is_animated();
                            let o_has_kf = mask.opacity.has_keyframe_at(&current_tc);
                            let o_prev = mask.opacity.previous_keyframe_time(&current_tc).is_some();
                            let o_next = mask.opacity.next_keyframe_time(&current_tc).is_some();
                            let o_kf_times: Vec<f64> = mask
                                .opacity
                                .keyframes()
                                .iter()
                                .map(|k| k.time_seconds())
                                .collect();
                            let o_prop_path = format!("mask:{}:opacity", mask.id);
                            let o_key = format!("mask:{}:opacity", mask.id);

                            let opacity_left = h_flex()
                                .w(px(380.))
                                .h(px(24.))
                                .pl(px(44.))
                                .pr_2()
                                .border_r_1()
                                .border_color(cx.theme().border)
                                .items_center()
                                .justify_between()
                                .text_xs()
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(timeline_stopwatch_nav(TimelineStopwatchNavArgs {
                                            state: &panel.state,
                                            layer_id: &layer.id,
                                            prop_path: &o_prop_path,
                                            is_animated: o_anim,
                                            has_kf_at_playhead: o_has_kf,
                                            has_prev_kf: o_prev,
                                            has_next_kf: o_next,
                                            cx,
                                        }))
                                        .child(
                                            div()
                                                .w(px(100.))
                                                .text_color(cx.theme().foreground)
                                                .child("Mask Opacity"),
                                        ),
                                )
                                .child(timeline_scrub(TimelineScrubArgs {
                                    id: (SharedString::from(format!(
                                        "tl_scrub_{}_{}_opacity",
                                        layer.id, mask.id
                                    )))
                                    .into(),
                                    label: "%",
                                    val_str: format!("{:.0}%", opacity_val),
                                    layer_id: layer.id.clone(),
                                    value_key: o_key,
                                    drag_factor: 0.5,
                                    wheel_step: 1.0,
                                    state: &panel.state,
                                    panel_entity,
                                    cx,
                                }));
                            let opacity_lane = timeline_keyframe_lane(TimelineKeyframeLaneArgs {
                                layer_id: &layer.id,
                                prop_path: &o_prop_path,
                                keyframe_times: &o_kf_times,
                                visible_span: (t_start, visible_duration),
                                current_time_secs,
                                fps,
                                playhead_percent,
                                panel_entity,
                                _state: &panel.state,
                                sel_keys: &panel.graph_sel_keys,
                                tl_marquee: panel.tl_marquee.clone(),
                                tl_geom: (panel.tl_lane_x, panel.tl_lane_w),
                                cx,
                            });

                            rows.push(
                                h_flex()
                                    .h(px(24.))
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .items_center()
                                    .child(opacity_left)
                                    .child(opacity_lane),
                            );

                            // 4. Mask Expansion
                            let exp_val = mask.expansion.evaluate_at(&current_tc);
                            let e_anim = mask.expansion.is_animated();
                            let e_has_kf = mask.expansion.has_keyframe_at(&current_tc);
                            let e_prev =
                                mask.expansion.previous_keyframe_time(&current_tc).is_some();
                            let e_next = mask.expansion.next_keyframe_time(&current_tc).is_some();
                            let e_kf_times: Vec<f64> = mask
                                .expansion
                                .keyframes()
                                .iter()
                                .map(|k| k.time_seconds())
                                .collect();
                            let e_prop_path = format!("mask:{}:expansion", mask.id);
                            let e_key = format!("mask:{}:expansion", mask.id);

                            let exp_left = h_flex()
                                .w(px(380.))
                                .h(px(24.))
                                .pl(px(44.))
                                .pr_2()
                                .border_r_1()
                                .border_color(cx.theme().border)
                                .items_center()
                                .justify_between()
                                .text_xs()
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(timeline_stopwatch_nav(TimelineStopwatchNavArgs {
                                            state: &panel.state,
                                            layer_id: &layer.id,
                                            prop_path: &e_prop_path,
                                            is_animated: e_anim,
                                            has_kf_at_playhead: e_has_kf,
                                            has_prev_kf: e_prev,
                                            has_next_kf: e_next,
                                            cx,
                                        }))
                                        .child(
                                            div()
                                                .w(px(100.))
                                                .text_color(cx.theme().foreground)
                                                .child("Mask Expansion"),
                                        ),
                                )
                                .child(timeline_scrub(TimelineScrubArgs {
                                    id: (SharedString::from(format!(
                                        "tl_scrub_{}_{}_expansion",
                                        layer.id, mask.id
                                    )))
                                    .into(),
                                    label: "px",
                                    val_str: format!("{:.1}", exp_val),
                                    layer_id: layer.id.clone(),
                                    value_key: e_key,
                                    drag_factor: 0.5,
                                    wheel_step: 1.0,
                                    state: &panel.state,
                                    panel_entity,
                                    cx,
                                }));
                            let exp_lane = timeline_keyframe_lane(TimelineKeyframeLaneArgs {
                                layer_id: &layer.id,
                                prop_path: &e_prop_path,
                                keyframe_times: &e_kf_times,
                                visible_span: (t_start, visible_duration),
                                current_time_secs,
                                fps,
                                playhead_percent,
                                panel_entity,
                                _state: &panel.state,
                                sel_keys: &panel.graph_sel_keys,
                                tl_marquee: panel.tl_marquee.clone(),
                                tl_geom: (panel.tl_lane_x, panel.tl_lane_w),
                                cx,
                            });

                            rows.push(
                                h_flex()
                                    .h(px(24.))
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .items_center()
                                    .child(exp_left)
                                    .child(exp_lane),
                            );
                        }
                    }
                }
            }
        }
    }
    rows
}

impl TimelinePanel {
    pub fn new(state: Entity<EditorState>, cx: &mut Context<Self>) -> Self {
        let _subscription = cx.observe(&state, |_this, _state, cx| {
            cx.notify();
        });
        let expanded_layers = HashSet::new();
        let expanded_groups = HashSet::new();
        Self {
            focus_handle: cx.focus_handle(),
            state,
            _subscription,
            expanded_layers,
            expanded_groups,
            tl_combos: HashMap::new(),
            tl_combo_subs: HashMap::new(),
            tl_parent_fp: HashMap::new(),
            context_menu: None,
            layer_rename: None,
            is_scrubbing_ruler: false,
            last_scrub_frame: None,
            ruler_origin_x: 380.0,
            ruler_width: 1000.0,
            graph_plot_origin_x: 0.0,
            graph_plot_width: 1000.0,
            graph_plot_origin_y: 0.0,
            graph_plot_height: 180.0,
            tl_lane_x: 0.0,
            tl_lane_w: 1000.0,
            drag_action: None,
            drag_last_x: 0.0,
            scrub_layer: None,
            scrub_key: None,
            scrub_last_x: None,
            scrub_moved: false,
            scrub_factor: 1.0,
            graph_drag: None,
            graph_sel_keys: Vec::new(),
            graph_marquee: None,
            tl_marquee: None,
            graph_tan_drag: None,
            easing_dropdown_open: false,
            animation_dropdown_open: false,
            ease_btn_pos: None,
            anim_btn_pos: None,
            graph_tab: GraphTab::Value,
            graph_isolate: false,
            graph_show_grid: true,
            graph_show_keys: true,
            graph_hidden: HashSet::new(),
            graph_search: String::new(),
            graph_view: None,
            reorder_drag: None,
            reorder_hover: None,
            reorder_start_y: 0.0,
            keyframe_drag: None,
            timeline_zoom: 1.0,
            timeline_view_t0: 0.0,
            zoom_scrub: None,
            zoom_scrub_moved: false,
        }
    }

    /// Visible time span (start_time_s, visible_duration_s) for the timeline lanes and ruler.
    /// Zoom 1.0 fits the whole comp; below 1.0 (min 0.25) the comp hugs
    /// the left with padding on the right (zoom-out pins left).
    pub fn visible_time_span(&self, total_duration: f64) -> (f64, f64) {
        let zoom = (self.timeline_zoom as f64).clamp(0.25, 16.0);
        let visible_duration = (total_duration / zoom).max(0.05);
        if visible_duration >= total_duration {
            // Zoomed out past fit: lock left-aligned with padding right.
            return (0.0, visible_duration);
        }
        let max_start = (total_duration - visible_duration).max(0.0);
        let start = self.timeline_view_t0.clamp(0.0, max_start);
        (start, visible_duration)
    }

    /// Zoom in on the timeline, pinned on the view's right edge.
    pub fn zoom_in(&mut self, total_duration: f64) {
        let new_zoom = (self.timeline_zoom * 1.5).min(16.0);
        self.set_zoom(new_zoom, total_duration);
    }

    /// Zoom out on the timeline, pinned on the view's left edge.
    pub fn zoom_out(&mut self, total_duration: f64) {
        let new_zoom = (self.timeline_zoom / 1.5).max(0.25);
        self.set_zoom(new_zoom, total_duration);
    }

    /// Reset zoom back to 100% (fit full composition duration).
    pub fn zoom_reset(&mut self) {
        self.timeline_zoom = 1.0;
        self.timeline_view_t0 = 0.0;
    }

    /// Set explicit zoom factor. Zooming IN pins the view's right edge
    /// (content grows leftward); zooming OUT pins the left edge at zero
    /// (content shrinks rightward). Below fit the comp hugs the left
    /// with padding on the right.
    pub fn set_zoom(&mut self, new_zoom: f32, total_duration: f64) {
        // Capture the pre-zoom span before touching `timeline_zoom`
        // (the span reader uses the stored zoom).
        let (cur_t0, cur_vis) = self.visible_time_span(total_duration);
        let zooming_in = new_zoom >= self.timeline_zoom;
        self.timeline_zoom = new_zoom.clamp(0.25, 16.0);
        if (self.timeline_zoom - 1.0).abs() < 0.001 {
            self.timeline_zoom = 1.0;
            self.timeline_view_t0 = 0.0;
            return;
        }
        let new_visible = total_duration / self.timeline_zoom as f64;
        if new_visible >= total_duration {
            // Below 100%: left-aligned padding, no pan window.
            self.timeline_view_t0 = 0.0;
            return;
        }
        let max_start = (total_duration - new_visible).max(0.0);
        self.timeline_view_t0 = if zooming_in {
            (cur_t0 + cur_vis - new_visible).clamp(0.0, max_start)
        } else {
            cur_t0.clamp(0.0, max_start)
        };
    }

    /// Pan timeline view window to the left.
    pub fn pan_left(&mut self, total_duration: f64) {
        let (_, vis_dur) = self.visible_time_span(total_duration);
        // Zoomed out past fit: view is locked left, nothing to pan.
        if vis_dur >= total_duration {
            return;
        }
        let step = vis_dur * 0.25;
        self.timeline_view_t0 = (self.timeline_view_t0 - step).max(0.0);
    }

    /// Pan timeline view window to the right.
    pub fn pan_right(&mut self, total_duration: f64) {
        let (start, vis_dur) = self.visible_time_span(total_duration);
        // Zoomed out past fit: view is locked left, nothing to pan.
        if vis_dur >= total_duration {
            return;
        }
        let max_start = (total_duration - vis_dur).max(0.0);
        let step = vis_dur * 0.25;
        self.timeline_view_t0 = (start + step).min(max_start);
    }

    /// Begin renaming a layer (Enter commits, blur cancels).
    pub fn begin_layer_rename(
        &mut self,
        lid: &str,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = cx.new(|cx| {
            let mut st = InputState::new(window, cx);
            st.set_value(initial, window, cx);
            st
        });
        let st = self.state.clone();
        let lid_s = lid.to_string();
        let sub = cx.subscribe(
            &editor,
            move |this: &mut Self, input: Entity<InputState>, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let text = input.read(cx).value().trim().to_string();
                    st.update(cx, |s, cx| {
                        s.rename_layer(&lid_s, &text);
                        cx.notify();
                    });
                    this.layer_rename = None;
                    cx.notify();
                }
                InputEvent::Blur => {
                    this.layer_rename = None;
                    cx.notify();
                }
                _ => {}
            },
        );
        self.layer_rename = Some(LayerRenameEditor {
            target: lid.to_string(),
            editor: editor.clone(),
            _sub: sub,
        });
        let handle = editor.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    pub fn open_context_menu(&mut self, target: ContextMenuTarget, pos: Point<Pixels>) {
        self.context_menu = Some(ContextMenuState { target, pos });
    }

    pub fn close_context_menu(&mut self) {
        self.context_menu = None;
    }

    /// Open keyboard entry for a timeline value row (`tl:<layer>:<key>`).
    /// Manual value entry for a selected spline/graph keyframe. Mirrors
    /// `begin_timeline_value_edit` with a `gk:{layer}:{path}:{ms}` edit key;
    /// `commit_typed_value` keeps the key's time and writes only the value.
    pub fn begin_graph_key_value_edit(
        &mut self,
        layer_id: &str,
        path: &str,
        at_ms: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prop = format!("gk:{layer_id}:{path}:{at_ms}");
        let at_s = at_ms as f64 / 1000.0;
        let initial = self
            .state
            .read(cx)
            .graph_key_current_value(layer_id, path, at_s)
            .map(|v| {
                if (v - v.round()).abs() < 1e-4 {
                    format!("{}", v.round() as i64)
                } else {
                    format!("{v:.2}")
                }
            })
            .unwrap_or_default();
        let editor = cx.new(|cx| {
            let mut st = InputState::new(window, cx);
            st.set_value(initial, window, cx);
            st.select_all(window, cx);
            st
        });
        let st = self.state.clone();
        let sub = cx.subscribe(
            &editor,
            move |_: &mut Self, input: Entity<InputState>, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    let text = input.read(cx).value().trim().to_string();
                    st.update(cx, |s, cx| {
                        if s.value_edit_key.is_some() {
                            s.commit_typed_value(&text);
                            s.end_value_edit_state();
                            cx.notify();
                        }
                    });
                }
                _ => {}
            },
        );
        let handle = editor.read(cx).focus_handle(cx);
        self.state.update(cx, |s, _| {
            s.value_edit_key = Some(prop);
            s.value_editor = Some(editor);
            s.value_editor_sub = Some(sub);
        });
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Mirrors `PropertiesPanel::begin_value_edit` with layer-targeted keys.
    pub fn begin_timeline_value_edit(
        &mut self,
        layer_id: &str,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prop = format!("tl:{layer_id}:{key}");
        let initial = self
            .state
            .read(cx)
            .timeline_current_value(layer_id, key)
            .map(|v| {
                if (v - v.round()).abs() < 1e-4 {
                    format!("{}", v.round() as i64)
                } else {
                    format!("{v:.2}")
                }
            })
            .unwrap_or_default();
        let editor = cx.new(|cx| {
            let mut st = InputState::new(window, cx);
            st.set_value(initial, window, cx);
            st.select_all(window, cx);
            st
        });
        let st = self.state.clone();
        let sub = cx.subscribe(
            &editor,
            move |_: &mut Self, input: Entity<InputState>, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    let text = input.read(cx).value().trim().to_string();
                    st.update(cx, |s, cx| {
                        if s.value_edit_key.is_some() {
                            s.commit_typed_value(&text);
                            s.end_value_edit_state();
                            cx.notify();
                        }
                    });
                }
                _ => {}
            },
        );
        let handle = editor.read(cx).focus_handle(cx);
        self.state.update(cx, |s, _| {
            s.value_edit_key = Some(prop);
            s.value_editor = Some(editor);
            s.value_editor_sub = Some(sub);
        });
        window.focus(&handle, cx);
        cx.notify();
    }

    pub fn standalone(cx: &mut Context<Self>) -> Self {
        let state = cx.new(|_| EditorState::new());
        Self::new(state, cx)
    }

    pub fn is_layer_expanded(&self, id: &str) -> bool {
        self.expanded_layers.contains(id)
    }

    pub fn toggle_layer_expanded(&mut self, id: &str) {
        if self.expanded_layers.contains(id) {
            self.expanded_layers.remove(id);
        } else {
            self.expanded_layers.insert(id.to_string());
        }
    }

    pub fn set_layer_expanded(&mut self, id: &str, expanded: bool) {
        if expanded {
            self.expanded_layers.insert(id.to_string());
        } else {
            self.expanded_layers.remove(id);
        }
    }

    pub fn is_group_expanded(&self, key: &str) -> bool {
        self.expanded_groups.contains(key)
    }

    pub fn toggle_group_expanded(&mut self, key: &str) {
        if self.expanded_groups.contains(key) {
            self.expanded_groups.remove(key);
        } else {
            self.expanded_groups.insert(key.to_string());
        }
    }

    pub fn set_group_expanded(&mut self, key: &str, expanded: bool) {
        if expanded {
            self.expanded_groups.insert(key.to_string());
        } else {
            self.expanded_groups.remove(key);
        }
    }

    /// Reset the graph viewport to auto-fit (AE Fit View [F]).
    pub fn reset_graph_view(&mut self) {
        self.graph_view = None;
    }

    /// Toggle a legend series' visibility (AE per-series eye).
    pub fn toggle_graph_series(&mut self, key: &str) {
        if self.graph_hidden.contains(key) {
            self.graph_hidden.remove(key);
        } else {
            self.graph_hidden.insert(key.to_string());
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn state(&self) -> &Entity<EditorState> {
        &self.state
    }
}

impl EventEmitter<PanelEvent> for TimelinePanel {}

impl Focusable for TimelinePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TimelinePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Retain + provision row Comboboxes (blend / matte / parent) before
        // the state read-guard below: entity creation needs `&mut cx`.
        // Stable per-layer keys; the selected index is re-synced every
        // render and parent option lists are fingerprinted, so undo,
        // renames and add/remove never show stale picks.
        {
            // Owned snapshots (guard dropped before any `cx.new`).
            let rows: Vec<TimelineLayerRow> = {
                let st = self.state.read(cx);
                match st.active_composition() {
                    Some(comp) => comp
                        .layers
                        .iter()
                        .map(|l| {
                            let cands = parent_candidates(st, &l.id);
                            (
                                l.id.clone(),
                                l.blend_mode,
                                l.matte_mode,
                                l.parent_id.clone(),
                                cands,
                                l.masks.iter().map(|m| (m.id.clone(), m.mode)).collect(),
                            )
                        })
                        .collect(),
                    None => Vec::new(),
                }
            };
            let mut live: HashSet<String> = HashSet::new();
            for (lid, bm, matte, parent, cands, masks) in &rows {
                live.insert(format!("tl_blend_{lid}"));
                live.insert(format!("tl_matte_{lid}"));
                live.insert(format!("tl_parent_{lid}"));
                for (mid, _) in masks.iter() {
                    live.insert(format!("tl_maskmode_{lid}_{mid}"));
                }
                // Blend Mode.
                let bm_idx = project::BlendMode::ALL
                    .iter()
                    .position(|b| b == bm)
                    .unwrap_or(0);
                let bm_key = format!("tl_blend_{lid}");
                if !self.tl_combos.contains_key(&bm_key) {
                    let delegate = SearchableVec::new(
                        project::BlendMode::ALL
                            .iter()
                            .map(|b| b.as_str().to_string())
                            .collect::<Vec<_>>(),
                    );
                    let cb = cx.new(|cx| {
                        ComboboxState::new(delegate, vec![IndexPath::new(bm_idx)], window, cx)
                    });
                    let s_b = self.state.clone();
                    let lid_c = lid.clone();
                    let sub = cx.subscribe(
                        &cb,
                        move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                            let vals = match event {
                                ComboboxEvent::Confirm(v) => v,
                                ComboboxEvent::Change(v) => v,
                            };
                            if let Some(name) = vals.first() {
                                apply_blend_mode_option(&s_b, &lid_c, name, cx);
                            }
                        },
                    );
                    self.tl_combos.insert(bm_key.clone(), cb);
                    self.tl_combo_subs.insert(bm_key, sub);
                }
                // Track Matte.
                let m_idx = track_matte_index(*matte);
                let m_key = format!("tl_matte_{lid}");
                if !self.tl_combos.contains_key(&m_key) {
                    let delegate = SearchableVec::new(
                        TRACK_MATTE_OPTIONS
                            .iter()
                            .map(|s| s.to_string())
                            .collect::<Vec<_>>(),
                    );
                    let cb = cx.new(|cx| {
                        ComboboxState::new(delegate, vec![IndexPath::new(m_idx)], window, cx)
                    });
                    let s_m = self.state.clone();
                    let lid_c = lid.clone();
                    let sub = cx.subscribe(
                        &cb,
                        move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                            let vals = match event {
                                ComboboxEvent::Confirm(v) => v,
                                ComboboxEvent::Change(v) => v,
                            };
                            if let Some(name) = vals.first() {
                                apply_track_matte_option(&s_m, &lid_c, name, cx);
                            }
                        },
                    );
                    self.tl_combos.insert(m_key.clone(), cb);
                    self.tl_combo_subs.insert(m_key, sub);
                }
                // Parent Layer (dynamic candidates → fingerprint).
                let mut opts = vec!["None (unparent)".to_string()];
                let mut sel_idx = 0usize;
                for (i, (cid, cname)) in cands.iter().enumerate() {
                    if parent.as_deref() == Some(cid.as_str()) {
                        sel_idx = i + 1;
                    }
                    opts.push(format!("{cname} ({cid})"));
                }
                let fp = format!("{sel_idx}|{}", opts.join("|"));
                let p_key = format!("tl_parent_{lid}");
                if self.tl_parent_fp.get(lid) != Some(&fp) {
                    self.tl_combos.remove(&p_key);
                    self.tl_combo_subs.remove(&p_key);
                    self.tl_parent_fp.insert(lid.clone(), fp);
                }
                if !self.tl_combos.contains_key(&p_key) {
                    let delegate = SearchableVec::new(opts);
                    let cb = cx.new(|cx| {
                        ComboboxState::new(delegate, vec![IndexPath::new(sel_idx)], window, cx)
                    });
                    let s_p = self.state.clone();
                    let lid_c = lid.clone();
                    let cands_c = cands.clone();
                    let sub = cx.subscribe(
                        &cb,
                        move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                            let vals = match event {
                                ComboboxEvent::Confirm(v) => v,
                                ComboboxEvent::Change(v) => v,
                            };
                            if let Some(name) = vals.first() {
                                apply_parent_option(&s_p, &lid_c, name, &cands_c, cx);
                            }
                        },
                    );
                    self.tl_combos.insert(p_key.clone(), cb);
                    self.tl_combo_subs.insert(p_key, sub);
                }
                // Mask Mode Comboboxes.
                for (mid, mode) in masks.iter() {
                    let key = format!("tl_maskmode_{lid}_{mid}");
                    if !self.tl_combos.contains_key(&key) {
                        let idx = project::MaskMode::ALL
                            .iter()
                            .position(|m| m == mode)
                            .unwrap_or(0);
                        let delegate = SearchableVec::new(
                            project::MaskMode::ALL
                                .iter()
                                .map(|m| m.label().to_string())
                                .collect::<Vec<_>>(),
                        );
                        let cb = cx.new(|cx| {
                            ComboboxState::new(delegate, vec![IndexPath::new(idx)], window, cx)
                        });
                        let s_m = self.state.clone();
                        let lid_c = lid.clone();
                        let mid_c = mid.clone();
                        let sub = cx.subscribe(
                            &cb,
                            move |_, _, event: &ComboboxEvent<SearchableVec<String>>, cx| {
                                let vals = match event {
                                    ComboboxEvent::Confirm(v) => v,
                                    ComboboxEvent::Change(v) => v,
                                };
                                if let Some(name) = vals.first() {
                                    if let Some(mode) = project::MaskMode::from_label(name) {
                                        s_m.update(cx, |s, cx| {
                                            let _ = s.set_mask_mode(&lid_c, &mid_c, mode);
                                            cx.notify();
                                        });
                                    }
                                }
                            },
                        );
                        self.tl_combos.insert(key.clone(), cb);
                        self.tl_combo_subs.insert(key, sub);
                    }
                }
            }
            self.tl_combos.retain(|k, _| live.contains(k));
            self.tl_combo_subs.retain(|k, _| live.contains(k));
            self.tl_parent_fp
                .retain(|k, _| rows.iter().any(|(lid, _, _, _, _, _)| lid == k));
            // Re-sync selections that drifted (undo, other-panel edits).
            for (lid, bm, matte, _, _, masks) in &rows {
                let mut wants = vec![
                    (
                        format!("tl_blend_{lid}"),
                        project::BlendMode::ALL
                            .iter()
                            .position(|b| b == bm)
                            .unwrap_or(0),
                        bm.as_str().to_string(),
                    ),
                    (
                        format!("tl_matte_{lid}"),
                        track_matte_index(*matte),
                        track_matte_label(*matte).to_string(),
                    ),
                ];
                for (mid, mode) in masks.iter() {
                    wants.push((
                        format!("tl_maskmode_{lid}_{mid}"),
                        project::MaskMode::ALL
                            .iter()
                            .position(|m| m == mode)
                            .unwrap_or(0),
                        mode.label().to_string(),
                    ));
                }
                for (key, want_idx, want_label) in wants {
                    if let Some(cb) = self.tl_combos.get(&key) {
                        sync_combo_selection(cb, want_idx, &want_label, window, cx);
                    }
                }
            }
        }
        let state = self.state.read(cx);
        let comp_opt = state.active_composition();
        let current_tc = state.clock.timecode();
        let current_frame = state.clock.current_frame();
        let total_frames = comp_opt.map(|c| c.duration.frames()).unwrap_or(150);
        let is_playing = state.is_playing;
        let fps = comp_opt.map(|c| c.frame_rate).unwrap_or(30.0);
        let total_duration_secs = comp_opt.map(|c| c.duration_seconds()).unwrap_or(5.0);
        let current_time_secs = state.clock.position_seconds();
        let (t_start, visible_duration) = self.visible_time_span(total_duration_secs);
        let mut t_start = t_start;
        if self.timeline_zoom > 1.0 {
            let max_start = (total_duration_secs - visible_duration).max(0.0);
            if current_time_secs < t_start {
                t_start = (current_time_secs - visible_duration * 0.1).clamp(0.0, max_start);
                self.timeline_view_t0 = t_start;
            } else if current_time_secs > t_start + visible_duration {
                t_start = (current_time_secs - visible_duration * 0.9).clamp(0.0, max_start);
                self.timeline_view_t0 = t_start;
            }
        }

        let s_start = self.state.clone();
        let s_step_prev = self.state.clone();
        let s_play = self.state.clone();
        let s_step_next = self.state.clone();
        let s_end = self.state.clone();
        let s_del_header = self.state.clone();

        let in_str = "00:00:00:00";
        let out_str = comp_opt
            .map(|c| format!("{}", c.duration))
            .unwrap_or_else(|| "00:00:05:00".to_string());

        let playhead_percent = if visible_duration > 0.0 {
            (((current_time_secs - t_start) / visible_duration) * 100.0).clamp(-10.0, 110.0) as f32
        } else {
            0.0
        };
        let panel_entity = cx.entity().clone();

        let mut timeline_rows: Vec<Div> = Vec::new();

        if let Some(comp) = comp_opt {
            for (idx, layer) in comp.layers.iter().enumerate() {
                timeline_rows.extend(render_timeline_layer_row(
                    self,
                    TimelineLayerRowArgs {
                        idx,
                        layer,
                        state,
                        current_tc,
                        fps,
                        current_time_secs,
                        t_start,
                        visible_duration,
                        playhead_percent,
                        panel_entity: &panel_entity,
                    },
                    cx,
                ));
            }
        }

        let p_root_up = panel_entity.clone();
        let p_root_up_out = panel_entity.clone();
        let s_root_up = self.state.clone();
        let s_root_up_out = self.state.clone();
        let p_root_move = panel_entity.clone();
        let s_root_move = self.state.clone();

        let mut root = div()
            .id("timeline_panel")
            .test_support()
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_mouse_move(move |event, window, cx| {
                // Zoom-percentage scrub: continues anywhere on the panel
                // (the label is small; the pointer leaves it immediately).
                if p_root_move.read(cx).zoom_scrub.is_some() {
                    let x = event.position.x / px(1.0);
                    p_root_move.update(cx, |this, cx| {
                        if let Some((start_x, z0)) = this.zoom_scrub {
                            let dx = x - start_x;
                            if dx.abs() > 3.0 {
                                this.zoom_scrub_moved = true;
                                // ~1% zoom per px, anchored at press.
                                this.set_zoom(z0 * (1.0 + dx / 100.0), total_duration_secs);
                                cx.notify();
                            }
                        }
                    });
                }
                if p_root_move.read(cx).is_scrubbing_ruler {
                    let cur_x = event.position.x / px(1.0);
                    let (ox, rw, t_start, vis_dur) = {
                        let p = p_root_move.read(cx);
                        let (s, d) = p.visible_time_span(total_duration_secs);
                        (p.ruler_origin_x, p.ruler_width, s, d)
                    };
                    let frac = ((cur_x - ox) / rw.max(1.0)).clamp(0.0, 1.0) as f64;
                    let target_time = (t_start + frac * vis_dur).clamp(0.0, total_duration_secs);
                    let fps = s_root_move
                        .read(cx)
                        .active_composition()
                        .map(|c| c.frame_rate)
                        .unwrap_or(30.0);
                    let target_frame = (target_time * fps).round() as i64;
                    let changed = p_root_move.update(cx, |this, _| {
                        if this.last_scrub_frame != Some(target_frame) {
                            this.last_scrub_frame = Some(target_frame);
                            true
                        } else {
                            false
                        }
                    });
                    if changed {
                        s_root_move.update(cx, |s, cx| {
                            s.preview_fast = true;
                            s.seek(target_time);
                            cx.notify();
                        });
                    }
                    return;
                }
                // Tangent-handle drag wins over keyframe drags.
                let ttdrag = p_root_move.read(cx).graph_tan_drag.clone();
                if let Some(mut td) = ttdrag {
                    let cur_x = event.position.x / px(1.0);
                    let cur_y = event.position.y / px(1.0);
                    let dx = cur_x - td.last_x;
                    let dy = cur_y - td.last_y;
                    if dx != 0.0 || dy != 0.0 {
                        // Measured plot geometry (cached every frame), not
                        // window-size guesses: guesses drift with panel
                        // width and Fit Sel zoom until handles crawl.
                        let (plot_w, plot_h) = {
                            let p = p_root_move.read(cx);
                            (p.graph_plot_width.max(50.0), p.graph_plot_height.max(50.0))
                        };
                        let seg_frac = (td.seg_t / td.span.max(1e-6)).max(1e-4);
                        let dhx = ((dx / plot_w) as f64 / seg_frac) as f32;
                        let nhx = (td.hx + dhx).clamp(0.0, 1.0);
                        let dhy = if td.seg_v.abs() > 1e-5 {
                            (-dy / plot_h * td.vspan) / td.seg_v
                        } else {
                            -dy / plot_h * 2.0
                        };
                        let nhy = (td.hy + dhy).clamp(-2.0, 2.0);
                        let (lid, path, at_s, is_in) =
                            (td.layer_id.clone(), td.path.clone(), td.at_s, td.is_in);
                        let (it, ot) = if is_in {
                            (Some((nhx, nhy)), None)
                        } else {
                            (None, Some((nhx, nhy)))
                        };
                        s_root_move.update(cx, |s, cx| {
                            s.preview_fast = true;
                            s.set_graph_key_tangents_live(&lid, &path, at_s, it, ot);
                            cx.notify();
                        });
                        td.hx = nhx;
                        td.hy = nhy;
                        td.last_x = cur_x;
                        td.last_y = cur_y;
                        td.moved = true;
                        p_root_move.update(cx, |this, cx| {
                            this.graph_tan_drag = Some(td);
                            cx.notify();
                        });
                    }
                    return;
                }
                // Spline/graph keyframe drag wins over layer-strip drags.
                let gdrag = p_root_move.read(cx).graph_drag.clone();
                if let Some(mut gd) = gdrag {
                    let cur_x = event.position.x / px(1.0);
                    let cur_y = event.position.y / px(1.0);
                    let dx = cur_x - gd.last_x;
                    let dy = cur_y - gd.last_y;
                    if dx != 0.0 || dy != 0.0 {
                        let (plot_w, plot_h) = {
                            let p = p_root_move.read(cx);
                            (p.graph_plot_width.max(50.0), p.graph_plot_height.max(50.0))
                        };
                        let dt = dx / plot_w * gd.span as f32;
                        let vspan = (gd.v_max - gd.v_min).max(1e-5);
                        let dv = -dy / plot_h * vspan;
                        // Current value of the dragged key.
                        let cur_v = graph_key_live_value(
                            s_root_move.read(cx),
                            &gd.layer_id,
                            &gd.path,
                            gd.at_s,
                        )
                        .unwrap_or(0.0);
                        let new_t = (gd.at_s + dt as f64).clamp(0.0, gd.duration);
                        let new_v = (cur_v + dv).clamp(gd.v_min, gd.v_max);
                        let lid = gd.layer_id.clone();
                        let path = gd.path.clone();
                        let at_s = gd.at_s;
                        // Applied per-move delta, shared with marquee
                        // followers (same time scale; the view value span
                        // is shared, so one dv fits all).
                        let dt_step = new_t - at_s;
                        let dv_step = new_v - cur_v;
                        let mut followers = gd.followers.clone();
                        s_root_move.update(cx, |s, cx| {
                            s.preview_fast = true;
                            s.move_graph_keyframe_live(&lid, &path, at_s, new_t, new_v);
                            for (flid, fpath, fcur) in followers.iter_mut() {
                                let fv = graph_key_live_value(s, flid, fpath, *fcur).unwrap_or(0.0);
                                let nt = (*fcur + dt_step).clamp(0.0, gd.duration);
                                let nv = (fv + dv_step).clamp(gd.v_min, gd.v_max);
                                s.move_graph_keyframe_live(flid, fpath, *fcur, nt, nv);
                                *fcur = nt;
                            }
                            cx.notify();
                        });
                        gd.at_s = new_t;
                        gd.last_x = cur_x;
                        gd.last_y = cur_y;
                        gd.moved = true;
                        gd.followers = followers;
                        p_root_move.update(cx, |this, cx| {
                            this.graph_drag = Some(gd);
                            cx.notify();
                        });
                    }
                    return;
                }
                // Graph marquee resize (spline mode only).
                if p_root_move.read(cx).graph_marquee.is_some() {
                    let (ox, oy, w, h) = {
                        let p = p_root_move.read(cx);
                        (
                            p.graph_plot_origin_x,
                            p.graph_plot_origin_y,
                            p.graph_plot_width,
                            p.graph_plot_height,
                        )
                    };
                    let fx = ((event.position.x / px(1.0) - ox) / w.max(1.0)).clamp(0.0, 1.0);
                    let fy = ((event.position.y / px(1.0) - oy) / h.max(1.0)).clamp(0.0, 1.0);
                    p_root_move.update(cx, |this, cx| {
                        if let Some(mq) = this.graph_marquee.as_mut() {
                            mq.fx1 = fx;
                            mq.fy1 = fy;
                        }
                        cx.notify();
                    });
                    return;
                }
                // Timeline-lane marquee resize (lanes mode only).
                if p_root_move.read(cx).tl_marquee.is_some() {
                    let cur_x = event.position.x / px(1.0);
                    p_root_move.update(cx, |this, cx| {
                        if let Some(mq) = this.tl_marquee.as_mut() {
                            mq.x1 = cur_x;
                        }
                        cx.notify();
                    });
                    return;
                }
                if let Some(mut kd) = p_root_move.read(cx).keyframe_drag.clone() {
                    let track_width = (window.bounds().size.width / px(1.0) - 380.0).max(200.0);
                    let cur_x = event.position.x / px(1.0);
                    let delta_px = cur_x - kd.initial_mouse_x;
                    if delta_px.abs() > 2.0 || kd.moved {
                        kd.moved = true;
                        let (_, vis_dur) =
                            p_root_move.read(cx).visible_time_span(total_duration_secs);
                        let delta_time_s = (delta_px / track_width) as f64 * vis_dur;
                        let target_time_s =
                            (kd.original_time_s + delta_time_s).clamp(0.0, total_duration_secs);
                        if (target_time_s - kd.current_time_s).abs() > 0.0001 {
                            let from_t = kd.current_time_s;
                            let mut followers = kd.followers.clone();
                            s_root_move.update(cx, |s, cx| {
                                if s.move_layer_keyframe_time(
                                    &kd.layer_id,
                                    &kd.prop_path,
                                    from_t,
                                    target_time_s,
                                ) {
                                    let tc = TimeCode::from_seconds(target_time_s, fps);
                                    s.clock.seek(tc);
                                }
                                // Marquee companions ride the same delta.
                                for (flid, fpath, forig, fcur) in followers.iter_mut() {
                                    let ftarget =
                                        (*forig + delta_time_s).clamp(0.0, total_duration_secs);
                                    if (ftarget - *fcur).abs() > 0.0001 {
                                        s.move_layer_keyframe_time(flid, fpath, *fcur, ftarget);
                                        *fcur = ftarget;
                                    }
                                }
                                cx.notify();
                            });
                            kd.current_time_s = target_time_s;
                            kd.followers = followers;
                            p_root_move.update(cx, |this, cx| {
                                this.keyframe_drag = Some(kd);
                                cx.notify();
                            });
                        }
                    }
                    return;
                }
                let action = p_root_move.read(cx).drag_action.clone();
                if let Some(action) = action {
                    let track_width = (window.bounds().size.width / px(1.0) - 380.0).max(200.0);
                    let (_, vis_dur) = p_root_move.read(cx).visible_time_span(total_duration_secs);
                    let visible_frames = (vis_dur * fps).max(1.0) as f32;
                    let pixels_per_frame = (track_width / visible_frames).max(0.5);
                    let cur_x = event.position.x / px(1.0);
                    match action {
                        TimelineDragAction::SlipLayer {
                            layer_id,
                            initial_mouse_x,
                            initial_in_frame,
                            initial_out_frame,
                        } => {
                            let delta_px = cur_x - initial_mouse_x;
                            let delta_frames = (delta_px / pixels_per_frame).round() as i64;
                            let dur = initial_out_frame - initial_in_frame;
                            s_root_move.update(cx, |s, cx| {
                                if let Some(comp) = s.active_composition_mut() {
                                    let comp_dur = comp.duration.frames();
                                    let fps = comp.frame_rate;
                                    let mut target_in = initial_in_frame + delta_frames;
                                    if target_in < 0 {
                                        target_in = 0;
                                    }
                                    if target_in + dur > comp_dur {
                                        target_in = (comp_dur - dur).max(0);
                                    }
                                    if let Some(layer) = comp.get_layer_mut(&layer_id) {
                                        layer.in_point = TimeCode::from_frames(target_in, fps);
                                        layer.out_point =
                                            TimeCode::from_frames(target_in + dur, fps);
                                    }
                                }
                                cx.notify();
                            });
                        }
                        TimelineDragAction::TrimIn {
                            layer_id,
                            initial_mouse_x,
                            initial_in_frame,
                            initial_out_frame,
                        } => {
                            let delta_px = cur_x - initial_mouse_x;
                            let delta_frames = (delta_px / pixels_per_frame).round() as i64;
                            let max_in = initial_out_frame - 1;
                            let target_in = (initial_in_frame + delta_frames).max(0).min(max_in);
                            s_root_move.update(cx, |s, cx| {
                                if let Some(comp) = s.active_composition_mut() {
                                    let fps = comp.frame_rate;
                                    if let Some(layer) = comp.get_layer_mut(&layer_id) {
                                        layer.in_point = TimeCode::from_frames(target_in, fps);
                                    }
                                }
                                cx.notify();
                            });
                        }
                        TimelineDragAction::TrimOut {
                            layer_id,
                            initial_mouse_x,
                            initial_in_frame,
                            initial_out_frame,
                        } => {
                            let delta_px = cur_x - initial_mouse_x;
                            let delta_frames = (delta_px / pixels_per_frame).round() as i64;
                            let min_out = initial_in_frame + 1;
                            s_root_move.update(cx, |s, cx| {
                                if let Some(comp) = s.active_composition_mut() {
                                    let comp_dur = comp.duration.frames();
                                    let fps = comp.frame_rate;
                                    let target_out = (initial_out_frame + delta_frames)
                                        .max(min_out)
                                        .min(comp_dur);
                                    if let Some(layer) = comp.get_layer_mut(&layer_id) {
                                        layer.out_point = TimeCode::from_frames(target_out, fps);
                                    }
                                }
                                cx.notify();
                            });
                        }
                    }
                } else {
                    // After Effects-style value scrub on timeline rows.
                    let scrub = {
                        let p = p_root_move.read(cx);
                        (
                            p.scrub_layer.clone(),
                            p.scrub_key.clone(),
                            p.scrub_last_x,
                            p.scrub_factor,
                        )
                    };
                    if let (Some(lid), Some(key), Some(last_x)) = (scrub.0, scrub.1, scrub.2) {
                        let cur_x = event.position.x / px(1.0);
                        let dx = cur_x - last_x;
                        if dx != 0.0 {
                            let factor = scrub.3;
                            s_root_move.update(cx, |s, cx| {
                                s.preview_fast = true;
                                s.nudge_timeline_value(&lid, &key, dx * factor);
                                cx.notify();
                            });
                            p_root_move.update(cx, |this, cx| {
                                this.scrub_last_x = Some(cur_x);
                                this.scrub_moved = true;
                                cx.notify();
                            });
                        }
                    }
                }
            })
            .on_mouse_up(MouseButton::Left, move |_event, window, cx| {
                // Finalize graph marquee → selection (before the drag
                // clears below; a press without drag selects nothing).
                if let Some(mq) = p_root_up.read(cx).graph_marquee.clone() {
                    let (hidden, isolate, speed_tab) = {
                        let p = p_root_up.read(cx);
                        (
                            p.graph_hidden.clone(),
                            p.graph_isolate,
                            p.graph_tab == GraphTab::Speed,
                        )
                    };
                    let (sel_lid, focus_path) = {
                        let s = s_root_up.read(cx);
                        (s.selected_layer_id.clone(), s.spline_prop_path.clone())
                    };
                    let mut picked = Vec::new();
                    if let Some(lid) = sel_lid {
                        let s = s_root_up.read(cx);
                        picked = marquee_pick_graph_keys(
                            &s.graph_series(&lid),
                            &lid,
                            &hidden,
                            isolate,
                            &focus_path,
                            speed_tab,
                            &mq,
                        );
                    }
                    p_root_up.update(cx, |this, cx| {
                        if mq.add {
                            for key in picked {
                                if !this.graph_sel_keys.iter().any(|s| {
                                    s.0 == key.0 && s.1 == key.1 && (s.2 - key.2).abs() <= 1e-9
                                }) {
                                    this.graph_sel_keys.push(key);
                                }
                            }
                        } else {
                            this.graph_sel_keys = picked;
                        }
                        this.graph_marquee = None;
                        cx.notify();
                    });
                }
                // Finalize lane marquee → selection on that prop row.
                if let Some(mq) = p_root_up.read(cx).tl_marquee.clone() {
                    let (lane_x, lane_w) = {
                        let p = p_root_up.read(cx);
                        (p.tl_lane_x, p.tl_lane_w)
                    };
                    let fx0 = ((mq.x0 - lane_x) / lane_w.max(1.0)).clamp(0.0, 1.0);
                    let fx1 = ((mq.x1 - lane_x) / lane_w.max(1.0)).clamp(0.0, 1.0);
                    let (a, b) = if fx0 <= fx1 { (fx0, fx1) } else { (fx1, fx0) };
                    let t_lo = mq.t_start + a as f64 * mq.duration;
                    let t_hi = mq.t_start + b as f64 * mq.duration;
                    let mut picked = Vec::new();
                    {
                        let s = s_root_up.read(cx);
                        for t in s.graph_key_times(&mq.layer_id, &mq.path) {
                            if t + 1e-9 >= t_lo && t - 1e-9 <= t_hi {
                                picked.push((mq.layer_id.clone(), mq.path.clone(), t));
                            }
                        }
                    }
                    p_root_up.update(cx, |this, cx| {
                        if mq.add {
                            for key in picked {
                                if !this.graph_sel_keys.iter().any(|s| {
                                    s.0 == key.0 && s.1 == key.1 && (s.2 - key.2).abs() <= 1e-9
                                }) {
                                    this.graph_sel_keys.push(key);
                                }
                            }
                        } else {
                            this.graph_sel_keys = picked;
                        }
                        this.tl_marquee = None;
                        cx.notify();
                    });
                }
                if let Some(kd) = p_root_up.read(cx).keyframe_drag.clone() {
                    if !kd.moved {
                        let target_tc = TimeCode::from_seconds(kd.original_time_s, fps);
                        s_root_up.update(cx, |s, cx| {
                            s.clock.seek(target_tc);
                            cx.notify();
                        });
                    }
                    p_root_up.update(cx, |this, cx| {
                        this.keyframe_drag = None;
                        cx.notify();
                    });
                }
                // Click (no drag) on a value pill opens keyboard entry.
                let edit = {
                    let p = p_root_up.read(cx);
                    match (&p.scrub_layer, &p.scrub_key) {
                        (Some(lid), Some(key)) if !p.scrub_moved => {
                            Some((lid.clone(), key.clone()))
                        }
                        _ => None,
                    }
                };
                // A graph-key press without movement is a click, not a
                // drag: undo the mousedown checkpoint so clicks leave the
                // undo stack untouched.
                let graph_clicked = p_root_up
                    .read(cx)
                    .graph_drag
                    .clone()
                    .map(|gd| !gd.moved)
                    .unwrap_or(false);
                let tan_clicked = p_root_up
                    .read(cx)
                    .graph_tan_drag
                    .clone()
                    .map(|td| !td.moved)
                    .unwrap_or(false);
                p_root_up.update(cx, |this, cx| {
                    this.is_scrubbing_ruler = false;
                    this.last_scrub_frame = None;
                    this.drag_action = None;
                    this.graph_drag = None;
                    this.graph_tan_drag = None;
                    this.scrub_layer = None;
                    this.scrub_key = None;
                    this.scrub_last_x = None;
                    this.scrub_moved = false;
                    this.keyframe_drag = None;
                    this.zoom_scrub = None;
                    this.zoom_scrub_moved = false;
                    cx.notify();
                });
                // Commit a layer reorder drop (dragged onto another row).
                if let (Some((drag_id, _)), Some(target)) = (
                    p_root_up.read(cx).reorder_drag.clone(),
                    p_root_up.read(cx).reorder_hover,
                ) {
                    s_root_up.update(cx, |s, cx| {
                        let _ = s.move_layer_to(&drag_id, target);
                        cx.notify();
                    });
                }
                p_root_up.update(cx, |this, cx| {
                    this.reorder_drag = None;
                    this.reorder_hover = None;
                    cx.notify();
                });
                s_root_up.update(cx, |s, cx| {
                    s.preview_fast = false;
                    if graph_clicked || tan_clicked {
                        s.undo();
                    }
                    cx.notify();
                });
                if let Some((lid, key)) = edit {
                    p_root_up.update(cx, |this, cx| {
                        this.begin_timeline_value_edit(&lid, &key, window, cx);
                    });
                }
            })
            .on_mouse_up_out(MouseButton::Left, move |_event, _window, cx| {
                p_root_up_out.update(cx, |this, cx| {
                    this.is_scrubbing_ruler = false;
                    this.last_scrub_frame = None;
                    this.drag_action = None;
                    this.graph_drag = None;
                    this.graph_tan_drag = None;
                    this.scrub_layer = None;
                    this.scrub_key = None;
                    this.scrub_last_x = None;
                    this.scrub_moved = false;
                    this.reorder_drag = None;
                    this.reorder_hover = None;
                    this.keyframe_drag = None;
                    this.zoom_scrub = None;
                    this.zoom_scrub_moved = false;
                    cx.notify();
                });
                s_root_up_out.update(cx, |s, cx| {
                    s.preview_fast = false;
                    cx.notify();
                });
            })
            // Header / Timecode & Transport (AE timeline toolbar chrome).
            .child(
                h_flex()
                    .px_3()
                    .py_1()
                    .border_b_1()
                    .border_color(ae::border())
                    .bg(ae::panel())
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    // Timecode display
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(ae::text())
                                    .child(format!(
                                        "Timeline: {}",
                                        comp_opt
                                            .map(|c| c.name.clone())
                                            .unwrap_or_else(|| "No Comp".to_string())
                                    )),
                            )
                            .child(
                                div()
                                    .id("timecode_display")
                                    .test_support()
                                    .px_2p5()
                                    .py_1()
                                    .bg(ae::bg())
                                    .rounded_md()
                                    .border_1()
                                    .border_color(ae::accent_border())
                                    .font_bold()
                                    .text_sm()
                                    .text_color(ae::timecode())
                                    .child(format!("{current_tc}")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .text_color(ae::dim())
                                    .child(format!("Frame {current_frame} / {total_frames}")),
                            ),
                    )
                    // Transport controls
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(
                                div().id("transport_start").test_support().child(
                                    Button::new("transport_start_btn")
                                        .compact()
                                        .tooltip("Go to Start (Home)")
                                        .child(icon_box(IconName::SkipBack))
                                        .on_click(move |_, _, cx| {
                                            s_start.update(cx, |s, cx| {
                                                s.jump_to_start();
                                                cx.notify();
                                            });
                                        }),
                                ),
                            )
                            .child(
                                div().id("transport_prev").test_support().child(
                                    Button::new("transport_prev_btn")
                                        .compact()
                                        .tooltip("Previous Frame (Left)")
                                        .child(icon_box(IconName::StepBack))
                                        .on_click(move |_, _, cx| {
                                            s_step_prev.update(cx, |s, cx| {
                                                s.step_backward();
                                                cx.notify();
                                            });
                                        }),
                                ),
                            )
                            .child(
                                div().id("transport_play").test_support().child(
                                    Button::new("transport_play_btn")
                                        .compact()
                                        .toggled(is_playing)
                                        .tooltip("Play / Pause (Space)")
                                        .child(
                                            h_flex()
                                                .gap_1()
                                                .items_center()
                                                .child(icon_box(if is_playing {
                                                    IconName::Pause
                                                } else {
                                                    IconName::Play
                                                }))
                                                .child(if is_playing { "Pause" } else { "Play" }),
                                        )
                                        .on_click(move |_, _, cx| {
                                            s_play.update(cx, |s, cx| {
                                                s.toggle_playback();
                                                cx.notify();
                                            });
                                        }),
                                ),
                            )
                            .child(
                                div().id("transport_next").test_support().child(
                                    Button::new("transport_next_btn")
                                        .compact()
                                        .tooltip("Next Frame (Right)")
                                        .child(icon_box(IconName::StepForward))
                                        .on_click(move |_, _, cx| {
                                            s_step_next.update(cx, |s, cx| {
                                                s.step_forward();
                                                cx.notify();
                                            });
                                        }),
                                ),
                            )
                            .child(
                                div().id("transport_end").test_support().child(
                                    Button::new("transport_end_btn")
                                        .compact()
                                        .tooltip("Go to End (End)")
                                        .child(icon_box(IconName::SkipForward))
                                        .on_click(move |_, _, cx| {
                                            s_end.update(cx, |s, cx| {
                                                s.jump_to_end();
                                                cx.notify();
                                            });
                                        }),
                                ),
                            )
                            .child({
                                let s_graph_tl = self.state.clone();
                                let s_graph_gr = self.state.clone();
                                let is_graph = self.state.read(cx).spline_editor_open;
                                h_flex()
                                    .p_0p5()
                                    .gap_0p5()
                                    .rounded_md()
                                    .bg(ae::bg())
                                    .border_1()
                                    .border_color(ae::border())
                                    .items_center()
                                    .child(
                                        div()
                                            .id("timeline_view_timeline")
                                            .test_support()
                                            .cursor_pointer()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(if !is_graph {
                                                ae::hover()
                                            } else {
                                                ae::transparent()
                                            })
                                            .text_color(if !is_graph {
                                                ae::white()
                                            } else {
                                                ae::dim()
                                            })
                                            .font_medium()
                                            .text_xs()
                                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                                s_graph_tl.update(cx, |s, cx| {
                                                    if s.spline_editor_open {
                                                        s.toggle_spline_editor();
                                                    }
                                                    cx.notify();
                                                });
                                            })
                                            .child("Timeline"),
                                    )
                                    .child(
                                        div()
                                            .id("timeline_view_graph")
                                            .test_support()
                                            .cursor_pointer()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(if is_graph {
                                                ae::hover()
                                            } else {
                                                ae::transparent()
                                            })
                                            .text_color(if is_graph {
                                                ae::white()
                                            } else {
                                                ae::dim()
                                            })
                                            .font_medium()
                                            .text_xs()
                                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                                s_graph_gr.update(cx, |s, cx| {
                                                    if !s.spline_editor_open {
                                                        s.toggle_spline_editor();
                                                    }
                                                    cx.notify();
                                                });
                                            })
                                            .child("Graph"),
                                    )
                            })
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    // Reorder is drag-and-drop onto rows.
                                    .child(
                                        div()
                                            .cursor_pointer()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(cx.theme().muted)
                                            .hover(|s| {
                                                s.bg(ae::danger()).text_color(ae::on_accent())
                                            })
                                            .text_xs()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                move |_event, _window, cx| {
                                                    s_del_header.update(cx, |s, cx| {
                                                        let _ = s.delete_selected_layer();
                                                        cx.notify();
                                                    });
                                                },
                                            )
                                            .child(
                                                h_flex()
                                                    .gap_0p5()
                                                    .items_center()
                                                    .child(icon_box(IconName::Trash))
                                                    .child("Delete"),
                                            ),
                                    )
                                    .child({
                                        let p_anim_btn = panel_entity.clone();
                                        let p_anim_click = panel_entity.clone();
                                        div()
                                            .id("timeline_action_presets_btn")
                                            .test_support()
                                            .cursor_pointer()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(cx.theme().muted)
                                            .hover(|s| {
                                                s.bg(cx.theme().accent)
                                                    .text_color(cx.theme().accent_foreground)
                                            })
                                            .text_xs()
                                            .on_prepaint(move |bounds, _window, cx| {
                                                let ox = bounds.origin.x / px(1.0);
                                                let oy = bounds.origin.y / px(1.0);
                                                p_anim_btn.update(cx, |this, _cx| {
                                                    this.anim_btn_pos = Some((ox, oy));
                                                });
                                            })
                                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                                p_anim_click.update(cx, |p, cx| {
                                                    p.animation_dropdown_open =
                                                        !p.animation_dropdown_open;
                                                    p.easing_dropdown_open = false;
                                                    cx.notify();
                                                });
                                            })
                                            .child("★ Animate ▾")
                                    }),
                            ),
                    )
                    // Duration & In/Out + Zoom Controls
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_3()
                            .px_2()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(div().child(format!("In: {in_str}")))
                                    .child(div().child(format!("Out: {out_str}"))),
                            )
                            .child({
                                let p_zin = panel_entity.clone();
                                let p_zout = panel_entity.clone();
                                let p_zres = panel_entity.clone();
                                let p_zscrub = panel_entity.clone();
                                let p_zupout = panel_entity.clone();
                                let p_zfit = panel_entity.clone();
                                let p_pan_l = panel_entity.clone();
                                let p_pan_r = panel_entity.clone();
                                let cur_z = self.timeline_zoom;
                                let dur = total_duration_secs;
                                let mut z_row = h_flex()
                                    .gap_1()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Zoom:"),
                                    )
                                    .child(
                                        div()
                                            .id("tl_zoom_out")
                                            .test_support()
                                            .cursor_pointer()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(cx.theme().muted)
                                            .hover(|s| {
                                                s.bg(cx.theme().accent)
                                                    .text_color(cx.theme().accent_foreground)
                                            })
                                            .text_xs()
                                            .font_bold()
                                            .child("-")
                                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                                p_zout.update(cx, |this, cx| {
                                                    this.zoom_out(dur);
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .child(
                                        div()
                                            .id("tl_zoom_reset")
                                            .test_support()
                                            .cursor_pointer()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(cx.theme().muted)
                                            .hover(|s| {
                                                s.bg(cx.theme().accent)
                                                    .text_color(cx.theme().accent_foreground)
                                            })
                                            .text_xs()
                                            .child(format!("{:.0}%", cur_z * 100.0))
                                            // Click resets; horizontal drag
                                            // scrubs the zoom live.
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                move |event, _window, cx| {
                                                    let start_x = event.position.x / px(1.0);
                                                    let z0 = cur_z;
                                                    p_zscrub.update(cx, |this, cx| {
                                                        this.zoom_scrub = Some((start_x, z0));
                                                        this.zoom_scrub_moved = false;
                                                        cx.notify();
                                                    });
                                                },
                                            )
                                            .on_mouse_up(
                                                MouseButton::Left,
                                                move |_event, _window, cx| {
                                                    // Plain click (no drag) resets to fit.
                                                    let was_scrub =
                                                        p_zres.read(cx).zoom_scrub_moved;
                                                    p_zres.update(cx, |this, cx| {
                                                        this.zoom_scrub = None;
                                                        this.zoom_scrub_moved = false;
                                                        if !was_scrub {
                                                            this.zoom_reset();
                                                        }
                                                        cx.notify();
                                                    });
                                                },
                                            )
                                            .on_mouse_up_out(
                                                MouseButton::Left,
                                                move |_event, _window, cx| {
                                                    p_zupout.update(cx, |this, cx| {
                                                        this.zoom_scrub = None;
                                                        this.zoom_scrub_moved = false;
                                                        cx.notify();
                                                    });
                                                },
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("tl_zoom_in")
                                            .test_support()
                                            .cursor_pointer()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(cx.theme().muted)
                                            .hover(|s| {
                                                s.bg(cx.theme().accent)
                                                    .text_color(cx.theme().accent_foreground)
                                            })
                                            .text_xs()
                                            .font_bold()
                                            .child("+")
                                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                                p_zin.update(cx, |this, cx| {
                                                    this.zoom_in(dur);
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .child(
                                        div()
                                            .id("tl_zoom_fit")
                                            .test_support()
                                            .cursor_pointer()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .bg(if (cur_z - 1.0).abs() < 0.01 {
                                                cx.theme().primary
                                            } else {
                                                cx.theme().muted
                                            })
                                            .text_color(if (cur_z - 1.0).abs() < 0.01 {
                                                cx.theme().primary_foreground
                                            } else {
                                                cx.theme().foreground
                                            })
                                            .hover(|s| {
                                                s.bg(cx.theme().accent)
                                                    .text_color(cx.theme().accent_foreground)
                                            })
                                            .text_xs()
                                            .child("Fit")
                                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                                p_zfit.update(cx, |this, cx| {
                                                    this.zoom_reset();
                                                    cx.notify();
                                                });
                                            }),
                                    );
                                if cur_z > 1.05 {
                                    z_row = z_row
                                        .child(
                                            div()
                                                .id("tl_pan_left")
                                                .test_support()
                                                .cursor_pointer()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .bg(cx.theme().muted)
                                                .hover(|s| {
                                                    s.bg(cx.theme().accent)
                                                        .text_color(cx.theme().accent_foreground)
                                                })
                                                .text_xs()
                                                .child("◀")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |_e, _w, cx| {
                                                        p_pan_l.update(cx, |this, cx| {
                                                            this.pan_left(dur);
                                                            cx.notify();
                                                        });
                                                    },
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("tl_pan_right")
                                                .test_support()
                                                .cursor_pointer()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .bg(cx.theme().muted)
                                                .hover(|s| {
                                                    s.bg(cx.theme().accent)
                                                        .text_color(cx.theme().accent_foreground)
                                                })
                                                .text_xs()
                                                .child("▶")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    move |_e, _w, cx| {
                                                        p_pan_r.update(cx, |this, cx| {
                                                            this.pan_right(dur);
                                                            cx.notify();
                                                        });
                                                    },
                                                ),
                                        );
                                }
                                z_row
                            }),
                    ),
            )
            // Time Ruler
            .child(
                h_flex()
                    .h(px(22.))
                    .border_b_1()
                    .border_color(ae::border())
                    .bg(ae::panel())
                    .text_xs()
                    .text_color(ae::dim())
                    .child(
                        div()
                            .w(px(380.))
                            .px_3()
                            .border_r_1()
                            .border_color(ae::border())
                            .child("Layer Name / Switches · Parent & Link"),
                    )
                    .child({
                        let p_ruler_down = panel_entity.clone();
                        let p_ruler_prep = panel_entity.clone();
                        let s_ruler_down = self.state.clone();
                        let mut ruler_track = div()
                            .id("ruler_track")
                            .test_support()
                            .flex_1()
                            .relative()
                            .h_full()
                            .overflow_hidden()
                            .cursor_col_resize()
                            .on_prepaint(move |bounds, _window, cx| {
                                let ox = bounds.origin.x / px(1.0);
                                let w = bounds.size.width / px(1.0);
                                p_ruler_prep.update(cx, |this, cx| {
                                    // 2px deadband: only notify when width actually changes
                                    // (prevents redundant layout passes every playback frame)
                                    let changed = (this.ruler_origin_x - ox).abs() > 2.0
                                        || (this.ruler_width - w).abs() > 2.0;
                                    this.ruler_origin_x = ox;
                                    this.ruler_width = w;
                                    if changed {
                                        cx.notify();
                                    }
                                });
                            })
                            .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                                let mx = event.position.x / px(1.0);
                                p_ruler_down.update(cx, |this, cx| {
                                    this.is_scrubbing_ruler = true;
                                    let frac = ((mx - this.ruler_origin_x)
                                        / this.ruler_width.max(1.0))
                                    .clamp(0.0, 1.0)
                                        as f64;
                                    let target_time = (t_start + frac * visible_duration)
                                        .clamp(0.0, total_duration_secs);
                                    let fps = s_ruler_down
                                        .read(cx)
                                        .active_composition()
                                        .map(|c| c.frame_rate)
                                        .unwrap_or(30.0);
                                    let target_frame = (target_time * fps).round() as i64;
                                    this.last_scrub_frame = Some(target_frame);
                                    s_ruler_down.update(cx, |s, cx| {
                                        s.preview_fast = true;
                                        s.seek(target_time);
                                        cx.notify();
                                    });
                                    cx.notify();
                                });
                            });

                        {
                            let num_ticks = 5;
                            let mut ticks_row =
                                h_flex().size_full().justify_between().px_3().items_center();
                            for i in 0..=num_ticks {
                                let t =
                                    t_start + (visible_duration * (i as f64 / num_ticks as f64));
                                // Padded zoom-out shows pre-zero space: pin
                                // labels at zero, positions stay truthful.
                                let tc = TimeCode::from_seconds(t.max(0.0), fps);
                                ticks_row = ticks_row.child(div().child(format!("{tc}")));
                            }
                            ruler_track = ruler_track.child(ticks_row).child(
                                // Playhead marker on ruler: Stitch Electric Cyan Needle + Diamond Crown
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .w(px(2.))
                                    .bg(ae::accent())
                                    .left(relative(playhead_percent / 100.0))
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(0.))
                                            .left(px(-4.))
                                            .w(px(10.))
                                            .h(px(10.))
                                            .rounded_xs()
                                            .bg(ae::accent()),
                                    ),
                            );
                        }

                        ruler_track
                    }),
            )
            // Tracks area: classic rows or spline/graph editor.
            .child({
                let p_tl_ctx = panel_entity.clone();
                if state.spline_editor_open {
                    let sel = state.selected_layer_id.clone();
                    let panel_for_search = panel_entity.clone();
                    let search_state =
                        window.use_keyed_state("tl_graph_search_input", cx, move |window, cx| {
                            let input = cx.new(|cx| {
                                InputState::new(window, cx).placeholder("Search properties...")
                            });
                            let subscription =
                                cx.subscribe(&input, move |_, input, event: &InputEvent, cx| {
                                    if !matches!(event, InputEvent::Change) {
                                        return;
                                    }
                                    let value = input.read(cx).value().to_string();
                                    panel_for_search.update(cx, |this, cx| {
                                        this.graph_search = value;
                                        cx.notify();
                                    });
                                });
                            (input, subscription)
                        });
                    let search_input_entity = search_state.read(cx).0.clone();
                    let gui = GraphUi {
                        tab: self.graph_tab,
                        isolate: self.graph_isolate,
                        show_grid: self.graph_show_grid,
                        show_keys: self.graph_show_keys,
                        hidden: self.graph_hidden.clone(),
                        view: self.graph_view,
                        drag: self.graph_drag.clone(),
                        sel_keys: self.graph_sel_keys.clone(),
                        marquee: self.graph_marquee.clone(),
                        search: self.graph_search.clone(),
                    };
                    h_flex()
                        .flex_1()
                        .size_full()
                        .overflow_hidden()
                        .child(
                            v_flex()
                                .id("timeline_graph_layer_list")
                                .w(px(380.))
                                .flex_none()
                                .h_full()
                                .border_r_1()
                                .border_color(ae::border())
                                .min_h_0()
                                .overflow_y_scroll()
                                .children(timeline_rows),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .h_full()
                                .min_h_0()
                                .min_w_0()
                                .overflow_hidden()
                                .child(render_graph_view(
                                    &self.state,
                                    &panel_entity,
                                    sel,
                                    &gui,
                                    &search_input_entity,
                                    cx,
                                )),
                        )
                        .into_any_element()
                } else {
                    v_flex()
                        .id("timeline")
                        .test_support()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .overflow_x_scroll()
                        .children(timeline_rows)
                        .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                            let pos = event.position;
                            p_tl_ctx.update(cx, |this, cx| {
                                this.open_context_menu(ContextMenuTarget::EmptyTrackArea, pos);
                                cx.notify();
                            });
                        })
                        .into_any_element()
                }
            });

        // Context Menu Overlay
        if let Some(ref ctx_menu) = self.context_menu {
            let p_close = panel_entity.clone();
            let s_menu = self.state.clone();

            let mut menu_items = v_flex().gap_0p5().p_1();

            match &ctx_menu.target {
                ContextMenuTarget::Layer(lid) => {
                    let target_lid = lid.clone();
                    let s1 = s_menu.clone();
                    let p1 = p_close.clone();
                    let s_del_top = s_menu.clone();
                    let p_del_top = p_close.clone();
                    let t_del_top = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_del_layer")
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| s.bg(ae::danger()).text_color(ae::on_accent()))
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_del_top.update(cx, |s, cx| {
                                    let _ = s.remove_layer_by_id(&t_del_top);
                                    cx.notify();
                                });
                                p_del_top.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Delete Layer"),
                    );

                    let t1 = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_dup_layer")
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s1.update(cx, |s, cx| {
                                    let _ = s.duplicate_layer(&t1);
                                    cx.notify();
                                });
                                p1.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Duplicate Layer"),
                    );

                    let s_cpy = s_menu.clone();
                    let p_cpy = p_close.clone();
                    let t_cpy = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_copy_layer")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_cpy.update(cx, |s, cx| {
                                    let _ = s.copy_layer(&t_cpy);
                                    cx.notify();
                                });
                                p_cpy.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Copy Layer"),
                    );

                    let has_tl_layer = s_menu.read(cx).layer_clipboard.is_some();
                    let s_pst = s_menu.clone();
                    let p_pst = p_close.clone();
                    let mut pst_item = div()
                        .id("timeline_ctx_paste_layer")
                        .test_support()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .text_xs();
                    if has_tl_layer {
                        pst_item = pst_item
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_pst.update(cx, |s, cx| {
                                    let _ = s.paste_copied_layer();
                                    cx.notify();
                                });
                                p_pst.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            });
                    } else {
                        pst_item = pst_item
                            .text_color(cx.theme().muted_foreground)
                            .cursor_not_allowed();
                    }
                    menu_items = menu_items.child(pst_item.child("Paste Layer"));

                    let layer_now = s_menu
                        .read(cx)
                        .active_composition()
                        .and_then(|c| c.get_layer(&target_lid).cloned());
                    let cur_blend = layer_now.as_ref().map(|l| l.blend_mode);
                    let cur_matte = layer_now.as_ref().map(|l| l.matte_mode);
                    let is_locked = layer_now.as_ref().is_some_and(|l| l.locked);
                    let is_solo = layer_now.as_ref().is_some_and(|l| l.solo);
                    let is_visible = layer_now.as_ref().is_some_and(|l| l.visible);
                    let is_nested = matches!(
                        layer_now.as_ref().map(|l| &l.source),
                        Some(project::LayerSource::NestedComposition { .. })
                    );
                    let has_remap = layer_now
                        .as_ref()
                        .is_some_and(|l| l.time_remapping.is_some());
                    let cur_name = layer_now
                        .as_ref()
                        .map(|l| l.name.clone())
                        .unwrap_or_default();
                    let p_ren = p_close.clone();
                    let t_ren = target_lid.clone();
                    let name_ren = cur_name.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_rename_layer")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                p_ren.update(cx, |this, cx| {
                                    this.begin_layer_rename(&t_ren, name_ren.clone(), window, cx);
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Rename Layer..."),
                    );
                    menu_items = menu_items.child(
                        div()
                            .px_2()
                            .pt_2()
                            .pb_0p5()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child("Blending Mode"),
                    );
                    menu_items = menu_items.child({
                        let mut row = div()
                            .id("timeline_ctx_blend_modes")
                            .test_support()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .px_2()
                            .py_1();
                        for mode in [
                            BlendMode::Normal,
                            BlendMode::Dissolve,
                            BlendMode::Multiply,
                            BlendMode::Screen,
                            BlendMode::Add,
                            BlendMode::Subtract,
                            BlendMode::Difference,
                            BlendMode::Exclusion,
                            BlendMode::Darken,
                            BlendMode::Lighten,
                            BlendMode::ColorDodge,
                            BlendMode::ColorBurn,
                            BlendMode::HardLight,
                            BlendMode::SoftLight,
                            BlendMode::Overlay,
                            BlendMode::Hue,
                            BlendMode::Saturation,
                            BlendMode::Color,
                            BlendMode::Luminosity,
                        ] {
                            let s_chip = s_menu.clone();
                            let p_chip = p_close.clone();
                            let t_chip = target_lid.clone();
                            row = row.child(
                                div()
                                    .id(SharedString::from(format!(
                                        "timeline_ctx_blend_modes_{mode:?}"
                                    )))
                                    .test_support()
                                    .cursor_pointer()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .text_xs()
                                    .bg(if cur_blend == Some(mode) {
                                        cx.theme().accent
                                    } else {
                                        cx.theme().muted
                                    })
                                    .text_color(if cur_blend == Some(mode) {
                                        cx.theme().accent_foreground
                                    } else {
                                        cx.theme().foreground
                                    })
                                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                        s_chip.update(cx, |s, cx| {
                                            s.set_layer_blend_mode(&t_chip, mode);
                                            cx.notify();
                                        });
                                        p_chip.update(cx, |this, cx| {
                                            this.close_context_menu();
                                            cx.notify();
                                        });
                                    })
                                    .child(mode.as_str()),
                            );
                        }
                        row
                    });

                    menu_items = menu_items.child(
                        div()
                            .px_2()
                            .pt_2()
                            .pb_0p5()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().muted_foreground)
                            .child("Track Matte"),
                    );

                    menu_items = menu_items.child({
                        let mut row = div()
                            .id("timeline_ctx_matte_modes")
                            .test_support()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .px_2()
                            .py_1();
                        for (mode, mode_label) in [
                            (TrackMatteMode::None, "None"),
                            (TrackMatteMode::Alpha, "Alpha"),
                            (TrackMatteMode::AlphaInverted, "Alpha Inverted"),
                            (TrackMatteMode::Luma, "Luma"),
                            (TrackMatteMode::LumaInverted, "Luma Inverted"),
                        ] {
                            let s_chipm = s_menu.clone();
                            let p_chipm = p_close.clone();
                            let t_chipm = target_lid.clone();
                            row = row.child(
                                div()
                                    .id(SharedString::from(format!(
                                        "timeline_ctx_matte_modes_{mode_label}"
                                    )))
                                    .test_support()
                                    .cursor_pointer()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .text_xs()
                                    .bg(if cur_matte == Some(mode) {
                                        cx.theme().accent
                                    } else {
                                        cx.theme().muted
                                    })
                                    .text_color(if cur_matte == Some(mode) {
                                        cx.theme().accent_foreground
                                    } else {
                                        cx.theme().foreground
                                    })
                                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                        s_chipm.update(cx, |s, cx| {
                                            s.set_layer_track_matte(&t_chipm, mode, None);
                                            cx.notify();
                                        });
                                        p_chipm.update(cx, |this, cx| {
                                            this.close_context_menu();
                                            cx.notify();
                                        });
                                    })
                                    .child(mode_label),
                            );
                        }
                        row
                    });

                    let s_lock24 = s_menu.clone();
                    let p_lock24 = p_close.clone();
                    let t_lock24 = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_lock")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_lock24.update(cx, |s, cx| {
                                    s.toggle_layer_lock(&t_lock24);
                                    cx.notify();
                                });
                                p_lock24.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child(if is_locked {
                                "Unlock Layer"
                            } else {
                                "Lock Layer"
                            }),
                    );
                    let s_solo25 = s_menu.clone();
                    let p_solo25 = p_close.clone();
                    let t_solo25 = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_solo")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_solo25.update(cx, |s, cx| {
                                    s.toggle_layer_solo(&t_solo25);
                                    cx.notify();
                                });
                                p_solo25.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child(if is_solo {
                                "Unsolo Layer"
                            } else {
                                "Solo Layer"
                            }),
                    );
                    let s_visibility26 = s_menu.clone();
                    let p_visibility26 = p_close.clone();
                    let t_visibility26 = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_visibility")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_visibility26.update(cx, |s, cx| {
                                    s.toggle_layer_visibility(&t_visibility26);
                                    cx.notify();
                                });
                                p_visibility26.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child(if is_visible {
                                "Hide Layer"
                            } else {
                                "Show Layer"
                            }),
                    );
                    let s_precompose27 = s_menu.clone();
                    let p_precompose27 = p_close.clone();
                    let t_precompose27 = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_precompose")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_precompose27.update(cx, |s, cx| {
                                    let _ = s.precompose_layer(&t_precompose27);
                                    cx.notify();
                                });
                                p_precompose27.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Pre-compose Layer..."),
                    );
                    if is_nested {
                        let s_timeremap28 = s_menu.clone();
                        let p_timeremap28 = p_close.clone();
                        let t_timeremap28 = target_lid.clone();
                        menu_items = menu_items.child(
                            div()
                                .id("timeline_ctx_timeremap")
                                .test_support()
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs()
                                .hover(|s| {
                                    s.bg(cx.theme().accent)
                                        .text_color(cx.theme().accent_foreground)
                                })
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_timeremap28.update(cx, |s, cx| {
                                        s.toggle_time_remapping(&t_timeremap28);
                                        cx.notify();
                                    });
                                    p_timeremap28.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child(if has_remap {
                                    "Disable Time Remapping"
                                } else {
                                    "Enable Time Remapping"
                                }),
                        );
                        let s_freezeframe29 = s_menu.clone();
                        let p_freezeframe29 = p_close.clone();
                        let t_freezeframe29 = target_lid.clone();
                        menu_items = menu_items.child(
                            div()
                                .id("timeline_ctx_freezeframe")
                                .test_support()
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs()
                                .hover(|s| {
                                    s.bg(cx.theme().accent)
                                        .text_color(cx.theme().accent_foreground)
                                })
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_freezeframe29.update(cx, |s, cx| {
                                        let _ = s.freeze_frame_at_playhead(&t_freezeframe29);
                                        cx.notify();
                                    });
                                    p_freezeframe29.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Freeze Frame at Playhead"),
                        );
                    }
                    let s_msk = s_menu.clone();
                    let p_msk = p_close.clone();
                    let t_msk = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_add_mask")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_msk.update(cx, |s, cx| {
                                    let _ = s.add_mask_to_layer(&t_msk);
                                    cx.notify();
                                });
                                p_msk.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Add Mask"),
                    );

                    let s_null_l = s_menu.clone();
                    let p_null_l = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_new_null_layer")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_null_l.update(cx, |s, cx| {
                                    let _ = s.add_null_layer(None);
                                    cx.notify();
                                });
                                p_null_l.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("New Null Layer"),
                    );

                    let s2 = s_menu.clone();
                    let p2 = p_close.clone();
                    let t2 = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s2.update(cx, |s, cx| {
                                    s.reset_layer_transform(&t2);
                                    cx.notify();
                                });
                                p2.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Reset Transform"),
                    );

                    let s3 = s_menu.clone();
                    let p3 = p_close.clone();
                    let t3 = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_key_playhead")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s3.update(cx, |s, cx| {
                                    s.add_keyframe_to_all_transforms_at_playhead(&t3);
                                    cx.notify();
                                });
                                p3.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Add Keyframe to Transforms at CTI"),
                    );

                    let s_dkf = s_menu.clone();
                    let p_dkf = p_close.clone();
                    let t_dkf = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_del_all_kf")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| s.bg(ae::danger()).text_color(ae::on_accent()))
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_dkf.update(cx, |s, cx| {
                                    s.delete_all_keyframes_on_layer(&t_dkf);
                                    cx.notify();
                                });
                                p_dkf.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Delete All Keyframes"),
                    );

                    let s_piv = s_menu.clone();
                    let p_piv = p_close.clone();
                    let t_piv = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_piv.update(cx, |s, cx| {
                                    s.reset_layer_anchor_center(&t_piv);
                                    cx.notify();
                                });
                                p_piv.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Center Pivot"),
                    );

                    let s_tin = s_menu.clone();
                    let p_tin = p_close.clone();
                    let t_tin = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_tin.update(cx, |s, cx| {
                                    let current_tc = s.clock.timecode();
                                    let _ = s.trim_layer_in_point(&t_tin, current_tc);
                                    cx.notify();
                                });
                                p_tin.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Set In Point to Current Time ([)"),
                    );

                    let s_tout = s_menu.clone();
                    let p_tout = p_close.clone();
                    let t_tout = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_tout.update(cx, |s, cx| {
                                    let current_tc = s.clock.timecode();
                                    let _ = s.trim_layer_out_point(&t_tout, current_tc);
                                    cx.notify();
                                });
                                p_tout.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Set Out Point to Current Time (])"),
                    );

                    let s_full = s_menu.clone();
                    let p_full = p_close.clone();
                    let t_full = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_full.update(cx, |s, cx| {
                                    let _ = s.reset_layer_duration_to_comp(&t_full);
                                    cx.notify();
                                });
                                p_full.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Reset Duration to Full Comp"),
                    );

                    let s_spf = s_menu.clone();
                    let p_spf = p_close.clone();
                    let t_spf = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_spf.update(cx, |s, cx| {
                                    let _ = s.slip_layer(&t_spf, 5);
                                    cx.notify();
                                });
                                p_spf.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Slip Forward 5 Frames"),
                    );

                    let s_spb = s_menu.clone();
                    let p_spb = p_close.clone();
                    let t_spb = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_spb.update(cx, |s, cx| {
                                    let _ = s.slip_layer(&t_spb, -5);
                                    cx.notify();
                                });
                                p_spb.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Slip Backward 5 Frames"),
                    );

                    let s4 = s_menu.clone();
                    let p4 = p_close.clone();
                    let t4 = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s4.update(cx, |s, cx| {
                                    let _ = s.move_layer_up(&t4);
                                    cx.notify();
                                });
                                p4.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Move Up"),
                    );

                    let s5 = s_menu.clone();
                    let p5 = p_close.clone();
                    let t5 = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s5.update(cx, |s, cx| {
                                    let _ = s.move_layer_down(&t5);
                                    cx.notify();
                                });
                                p5.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Move Down"),
                    );

                    let s_adj = s_menu.clone();
                    let p_adj = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_new_adjustment")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_adj.update(cx, |s, cx| {
                                    let _ = s.add_adjustment_layer(None);
                                    cx.notify();
                                });
                                p_adj.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("New Adjustment Layer"),
                    );

                    let s_sol = s_menu.clone();
                    let p_sol = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_new_solid")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_sol.update(cx, |s, cx| {
                                    let _ = s.add_solid_layer(
                                        "New Solid",
                                        Color::from_rgba_u8(245, 158, 11, 255),
                                        0,
                                        0,
                                    );
                                    cx.notify();
                                });
                                p_sol.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("New Solid Layer"),
                    );

                    let s_txt = s_menu.clone();
                    let p_txt = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_new_text")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_txt.update(cx, |s, cx| {
                                    let _ = s.add_text_layer("New Text Layer", None);
                                    cx.notify();
                                });
                                p_txt.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("New Text Layer"),
                    );
                    let s_null = s_menu.clone();
                    let p_null = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_new_null")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_null.update(cx, |s, cx| {
                                    let _ = s.add_null_layer(None);
                                    cx.notify();
                                });
                                p_null.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("New Null Layer"),
                    );
                    let vis_s = s_menu.clone();
                    let vis_p = p_close.clone();
                    let vis_t = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_toggle_visibility")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                vis_s.update(cx, |s, cx| {
                                    s.toggle_layer_visibility(&vis_t);
                                    cx.notify();
                                });
                                vis_p.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Toggle Visibility"),
                    );
                    let solo_s = s_menu.clone();
                    let solo_p = p_close.clone();
                    let solo_t = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_toggle_solo")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                solo_s.update(cx, |s, cx| {
                                    s.toggle_layer_solo(&solo_t);
                                    cx.notify();
                                });
                                solo_p.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Toggle Solo"),
                    );
                    let lock_s = s_menu.clone();
                    let lock_p = p_close.clone();
                    let lock_t = target_lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_toggle_lock")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                lock_s.update(cx, |s, cx| {
                                    s.toggle_layer_lock(&lock_t);
                                    cx.notify();
                                });
                                lock_p.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Lock / Unlock Layer"),
                    );
                }
                ContextMenuTarget::Keyframe {
                    layer_id,
                    prop_path,
                    at_s,
                } => {
                    let kf_lid = layer_id.clone();
                    let kf_path = prop_path.clone();
                    let kf_at = *at_s;
                    // Current interpolation gets the checkmark (same read
                    // the spline panel uses).
                    let cur_interp = {
                        let st = s_menu.read(cx);
                        let fps = st
                            .active_composition()
                            .map(|c| c.frame_rate)
                            .unwrap_or(30.0);
                        let dur = st
                            .active_composition()
                            .map(|c| c.duration_seconds().max(0.01))
                            .unwrap_or(1.0);
                        st.get_spline_keyframe_points(&kf_lid, &kf_path)
                            .into_iter()
                            .find(|(t, _, _)| {
                                ((*t as f64) * dur - kf_at).abs() <= 0.5 / fps.max(1.0)
                            })
                            .map(|(_, _, i)| i)
                    };
                    let acc = cx.theme().accent;
                    let acc_fg = cx.theme().accent_foreground;
                    let kf_item =
                        |id: &'static str,
                         text: String,
                         checked: bool,
                         danger: bool,
                         on_pick: Box<dyn Fn(&mut App)>| {
                            let mut row = h_flex()
                                .id(id)
                                .test_support()
                                .gap_1()
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs()
                                .child(div().w(px(16.)).child(if checked { "✓" } else { "" }))
                                .child(text);
                            if danger {
                                row = row
                                    .hover(move |s| s.bg(ae::danger()).text_color(ae::on_accent()));
                            } else {
                                row = row.hover(move |s| s.bg(acc).text_color(acc_fg));
                            }
                            row.on_mouse_down(MouseButton::Left, move |_e, _w, cx| on_pick(cx))
                        };
                    let s_m = s_menu.clone();
                    let p_m = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .text_xs()
                            .text_color(ae::dim())
                            .font_semibold()
                            .py_0p5()
                            .px_2()
                            .child("Interpolation"),
                    );
                    for (id, label, interp) in [
                        (
                            "tl_ctx_kf_interp_linear",
                            "Linear",
                            project::KeyframeInterpolation::Linear,
                        ),
                        (
                            "tl_ctx_kf_interp_bezier",
                            "Bezier",
                            project::KeyframeInterpolation::Bezier,
                        ),
                        (
                            "tl_ctx_kf_interp_hold",
                            "Hold",
                            project::KeyframeInterpolation::Hold,
                        ),
                    ] {
                        let s_i = s_m.clone();
                        let p_i = p_m.clone();
                        let lid = kf_lid.clone();
                        let path = kf_path.clone();
                        menu_items = menu_items.child(kf_item(
                            id,
                            label.to_string(),
                            cur_interp == Some(interp),
                            false,
                            Box::new(move |cx: &mut App| {
                                s_i.update(cx, |s, cx| {
                                    s.set_graph_key_interp(&lid, &path, kf_at, interp);
                                    cx.notify();
                                });
                                p_i.update(cx, |t, cx| {
                                    t.close_context_menu();
                                    cx.notify();
                                });
                            }),
                        ));
                    }
                    menu_items = menu_items.child(
                        div()
                            .text_xs()
                            .text_color(ae::dim())
                            .font_semibold()
                            .py_0p5()
                            .px_2()
                            .child("Easing"),
                    );
                    for (id, ease) in [
                        ("tl_ctx_kf_ease_linear", KeyEase::Linear),
                        ("tl_ctx_kf_ease_in", KeyEase::EaseIn),
                        ("tl_ctx_kf_ease_out", KeyEase::EaseOut),
                        ("tl_ctx_kf_ease_hold", KeyEase::Hold),
                    ] {
                        let s_e = s_m.clone();
                        let p_e = p_m.clone();
                        let lid = kf_lid.clone();
                        let path = kf_path.clone();
                        menu_items = menu_items.child(kf_item(
                            id,
                            ease.label().to_string(),
                            false,
                            false,
                            Box::new(move |cx: &mut App| {
                                s_e.update(cx, |s, cx| {
                                    s.set_graph_key_easing(&lid, &path, kf_at, ease);
                                    cx.notify();
                                });
                                p_e.update(cx, |t, cx| {
                                    t.close_context_menu();
                                    cx.notify();
                                });
                            }),
                        ));
                    }
                    {
                        let s_g = s_m.clone();
                        let p_g = p_m.clone();
                        let t_g = kf_at;
                        menu_items = menu_items.child(kf_item(
                            "tl_ctx_kf_goto",
                            "Go to Keyframe".to_string(),
                            false,
                            false,
                            Box::new(move |cx: &mut App| {
                                s_g.update(cx, |s, cx| {
                                    s.seek(t_g);
                                    cx.notify();
                                });
                                p_g.update(cx, |t, cx| {
                                    t.close_context_menu();
                                    cx.notify();
                                });
                            }),
                        ));
                    }
                    {
                        let s_d = s_m.clone();
                        let p_d = p_m.clone();
                        let lid = kf_lid.clone();
                        let path = kf_path.clone();
                        menu_items = menu_items.child(kf_item(
                            "tl_ctx_kf_delete",
                            "Delete Keyframe".to_string(),
                            false,
                            true,
                            Box::new(move |cx: &mut App| {
                                s_d.update(cx, |s, cx| {
                                    s.remove_graph_keyframe(&lid, &path, kf_at);
                                    cx.notify();
                                });
                                p_d.update(cx, |t, cx| {
                                    t.close_context_menu();
                                    cx.notify();
                                });
                            }),
                        ));
                    }
                }
                ContextMenuTarget::Effect {
                    layer_id,
                    effect_id,
                } => {
                    let lid = layer_id.clone();
                    let eid = effect_id.clone();
                    let s1 = s_menu.clone();
                    let p1 = p_close.clone();
                    let l1 = lid.clone();
                    let e1 = eid.clone();
                    menu_items = menu_items.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s1.update(cx, |s, cx| {
                                    let _ = s.duplicate_layer_effect(&l1, &e1);
                                    cx.notify();
                                });
                                p1.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Duplicate Effect"),
                    );

                    let s2 = s_menu.clone();
                    let p2 = p_close.clone();
                    let l2 = lid.clone();
                    let e2 = eid.clone();
                    menu_items = menu_items.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s2.update(cx, |s, cx| {
                                    let _ = s.toggle_layer_effect_enabled(&l2, &e2);
                                    cx.notify();
                                });
                                p2.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Toggle Enabled"),
                    );

                    let s3 = s_menu.clone();
                    let p3 = p_close.clone();
                    let l3 = lid.clone();
                    let e3 = eid.clone();
                    menu_items = menu_items.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| s.bg(ae::danger()).text_color(ae::on_accent()))
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s3.update(cx, |s, cx| {
                                    let _ = s.remove_layer_effect(&l3, &e3);
                                    cx.notify();
                                });
                                p3.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Delete Effect"),
                    );
                }
                ContextMenuTarget::Property {
                    layer_id,
                    prop_path,
                } => {
                    let lid = layer_id.clone();
                    let path = *prop_path;

                    // 0. Show in Graph Editor
                    let s_gr = s_menu.clone();
                    let p_gr = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_show_in_graph")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_gr.update(cx, |s, cx| {
                                    s.spline_editor_open = true;
                                    s.set_spline_prop_path(path);
                                    cx.notify();
                                });
                                p_gr.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Show in Graph Editor"),
                    );

                    // 1. Reset Value
                    let s_rst = s_menu.clone();
                    let p_rst = p_close.clone();
                    let l_rst = lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_reset_value")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_rst.update(cx, |s, cx| {
                                    s.reset_layer_property(&l_rst, path);
                                    cx.notify();
                                });
                                p_rst.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Reset Value"),
                    );

                    let s_interp0 = s_menu.clone();
                    let p_interp0 = p_close.clone();
                    let l_interp0 = lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_interp_linear")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_interp0.update(cx, |s, cx| {
                                    s.set_property_interpolation(
                                        &l_interp0,
                                        path,
                                        project::KeyframeInterpolation::Linear,
                                    );
                                    cx.notify();
                                });
                                p_interp0.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Set Interpolation: Linear"),
                    );
                    let s_interp1 = s_menu.clone();
                    let p_interp1 = p_close.clone();
                    let l_interp1 = lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_interp_bezier")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_interp1.update(cx, |s, cx| {
                                    s.set_property_interpolation(
                                        &l_interp1,
                                        path,
                                        project::KeyframeInterpolation::Bezier,
                                    );
                                    cx.notify();
                                });
                                p_interp1.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Set Interpolation: Bezier"),
                    );
                    let s_interp2 = s_menu.clone();
                    let p_interp2 = p_close.clone();
                    let l_interp2 = lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_interp_hold")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_interp2.update(cx, |s, cx| {
                                    s.set_property_interpolation(
                                        &l_interp2,
                                        path,
                                        project::KeyframeInterpolation::Hold,
                                    );
                                    cx.notify();
                                });
                                p_interp2.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Set Interpolation: Hold"),
                    );
                    // 2. Modifier Graph...
                    let s3 = s_menu.clone();
                    let p3 = p_close.clone();
                    let l3 = lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_modifier_graph")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                crate::modifier_graph_view::open_modifier_graph_window(
                                    s3.clone(),
                                    l3.clone(),
                                    path.to_string(),
                                    window,
                                    cx,
                                );
                                p3.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Modifier Graph..."),
                    );

                    // Per-axis context (e.g. a two-value Property like
                    // `transform.position.x` right-clicked): also offer a
                    // whole-value binding so one graph fans both axes.
                    let per_axis_whole = [
                        "transform.position",
                        "transform.scale",
                        "transform.anchor_point",
                    ]
                    .iter()
                    .copied()
                    .find(|w| path == format!("{w}.x") || path == format!("{w}.y"));
                    if let Some(whole) = per_axis_whole {
                        let s_b = s_menu.clone();
                        let p_b = p_close.clone();
                        let l_b = lid.clone();
                        let whole_path = whole.to_string();
                        menu_items = menu_items.child(
                            div()
                                .id(SharedString::from(format!(
                                    "timeline_ctx_modifier_graph_both_{path}"
                                )))
                                .test_support()
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs()
                                .hover(|s| {
                                    s.bg(cx.theme().accent)
                                        .text_color(cx.theme().accent_foreground)
                                })
                                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                    crate::modifier_graph_view::open_modifier_graph_window(
                                        s_b.clone(),
                                        l_b.clone(),
                                        whole_path.clone(),
                                        window,
                                        cx,
                                    );
                                    p_b.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Modifier Graph (Both Axes)..."),
                        );
                    }

                    if path == "transform.position"
                        || path == "transform.scale"
                        || path == "transform.anchor_point"
                    {
                        let s_x = s_menu.clone();
                        let p_x = p_close.clone();
                        let l_x = lid.clone();
                        let path_x = format!("{path}.x");
                        menu_items = menu_items.child(
                            div()
                                .id(SharedString::from(format!(
                                    "timeline_ctx_modifier_graph_x_{path}"
                                )))
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs()
                                .hover(|s| {
                                    s.bg(cx.theme().accent)
                                        .text_color(cx.theme().accent_foreground)
                                })
                                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                    crate::modifier_graph_view::open_modifier_graph_window(
                                        s_x.clone(),
                                        l_x.clone(),
                                        path_x.clone(),
                                        window,
                                        cx,
                                    );
                                    p_x.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Modifier Graph (X)..."),
                        );

                        let s_y = s_menu.clone();
                        let p_y = p_close.clone();
                        let l_y = lid.clone();
                        let path_y = format!("{path}.y");
                        menu_items = menu_items.child(
                            div()
                                .id(SharedString::from(format!(
                                    "timeline_ctx_modifier_graph_y_{path}"
                                )))
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs()
                                .hover(|s| {
                                    s.bg(cx.theme().accent)
                                        .text_color(cx.theme().accent_foreground)
                                })
                                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                                    crate::modifier_graph_view::open_modifier_graph_window(
                                        s_y.clone(),
                                        l_y.clone(),
                                        path_y.clone(),
                                        window,
                                        cx,
                                    );
                                    p_y.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Modifier Graph (Y)..."),
                        );
                    }

                    // 3. Copy Link
                    let s_cp = s_menu.clone();
                    let p_cp = p_close.clone();
                    let l_cp = lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_copy_link")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_cp.update(cx, |s, cx| {
                                    s.copy_property_link(&l_cp, path);
                                    cx.notify();
                                });
                                p_cp.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Copy with Property Links"),
                    );

                    // 4. Paste as Property Link
                    let has_link = s_menu.read(cx).copied_property_link.is_some();
                    let s_pst = s_menu.clone();
                    let p_pst = p_close.clone();
                    let l_pst = lid.clone();
                    let mut pst_item = div()
                        .id("timeline_ctx_paste_link")
                        .test_support()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .text_xs();
                    if has_link {
                        pst_item = pst_item
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_pst.update(cx, |s, cx| {
                                    let _ = s.paste_property_link(&l_pst, path);
                                    cx.notify();
                                });
                                p_pst.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            });
                    } else {
                        pst_item = pst_item
                            .text_color(cx.theme().muted_foreground)
                            .cursor_not_allowed();
                    }
                    menu_items = menu_items.child(pst_item.child("Paste as Property Link"));

                    // 4b. Remove Property Link (if linked)
                    if s_menu.read(cx).is_layer_property_linked(&lid, path) {
                        let s_rm = s_menu.clone();
                        let p_rm = p_close.clone();
                        let l_rm = lid.clone();
                        menu_items = menu_items.child(
                            div()
                                .id("timeline_ctx_remove_link")
                                .test_support()
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs()
                                .text_color(ae::danger())
                                .hover(|s| s.bg(cx.theme().accent))
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_rm.update(cx, |s, cx| {
                                        s.remove_property_link(&l_rm, path);
                                        cx.notify();
                                    });
                                    p_rm.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Remove Property Link"),
                        );
                    }

                    // 4c. Remove Modifier Graph (if modifier present)
                    if s_menu
                        .read(cx)
                        .get_layer_modifier_graph(&lid, path)
                        .is_some()
                    {
                        let s_rm_mg = s_menu.clone();
                        let p_rm_mg = p_close.clone();
                        let l_rm_mg = lid.clone();
                        menu_items = menu_items.child(
                            div()
                                .id("timeline_ctx_remove_modifier_graph")
                                .test_support()
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs()
                                .text_color(ae::haze())
                                .hover(|s| s.bg(cx.theme().accent))
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_rm_mg.update(cx, |s, cx| {
                                        s.remove_layer_modifier_graph(&l_rm_mg, path);
                                        cx.notify();
                                    });
                                    p_rm_mg.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Remove Modifier Graph"),
                        );
                    }

                    // 5. Add/Remove Keyframe at CTI
                    let s1 = s_menu.clone();
                    let p1 = p_close.clone();
                    let l1 = lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_add_remove_kf")
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s1.update(cx, |s, cx| {
                                    s.toggle_layer_property_keyframe_at_playhead(&l1, path);
                                    cx.notify();
                                });
                                p1.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Add/Remove Keyframe at CTI"),
                    );

                    // 6. Toggle Stopwatch Animation
                    let s2 = s_menu.clone();
                    let p2 = p_close.clone();
                    let l2 = lid.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_toggle_stopwatch")
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s2.update(cx, |s, cx| {
                                    s.toggle_layer_property_animation(&l2, path);
                                    cx.notify();
                                });
                                p2.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Toggle Stopwatch Animation"),
                    );
                }
                ContextMenuTarget::Mask { layer_id, mask_id } => {
                    let lid = layer_id.clone();
                    let mid = mask_id.clone();
                    let s_del = s_menu.clone();
                    let p_del = p_close.clone();
                    let (l_del, m_del) = (lid.clone(), mid.clone());
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_delete_mask")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .text_color(ae::danger())
                            .hover(|s| s.bg(ae::danger().opacity(0.2)))
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_del.update(cx, |s, cx| {
                                    let _ = s.remove_layer_mask(&l_del, &m_del);
                                    cx.notify();
                                });
                                p_del.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Delete Mask"),
                    );

                    let s_inv = s_menu.clone();
                    let p_inv = p_close.clone();
                    let (l_inv, m_inv) = (lid.clone(), mid.clone());
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_toggle_mask_invert")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_inv.update(cx, |s, cx| {
                                    let _ = s.toggle_mask_invert(&l_inv, &m_inv);
                                    cx.notify();
                                });
                                p_inv.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Toggle Invert"),
                    );

                    let s_lock = s_menu.clone();
                    let p_lock = p_close.clone();
                    let (l_lock, m_lock) = (lid.clone(), mid.clone());
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_toggle_mask_lock")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_lock.update(cx, |s, cx| {
                                    let _ = s.toggle_mask_lock(&l_lock, &m_lock);
                                    cx.notify();
                                });
                                p_lock.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Toggle Lock"),
                    );
                }
                ContextMenuTarget::EmptyTrackArea => {
                    let s_adj = s_menu.clone();
                    let p_adj = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_new_adjustment")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_adj.update(cx, |s, cx| {
                                    let _ = s.add_adjustment_layer(None);
                                    cx.notify();
                                });
                                p_adj.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("New Adjustment Layer"),
                    );

                    let s_sol = s_menu.clone();
                    let p_sol = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_new_solid")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_sol.update(cx, |s, cx| {
                                    let _ = s.add_solid_layer(
                                        "New Solid",
                                        Color::from_rgba_u8(245, 158, 11, 255),
                                        0,
                                        0,
                                    );
                                    cx.notify();
                                });
                                p_sol.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("New Solid Layer"),
                    );

                    let s_txt = s_menu.clone();
                    let p_txt = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_new_text")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_txt.update(cx, |s, cx| {
                                    let _ = s.add_text_layer("New Text Layer", None);
                                    cx.notify();
                                });
                                p_txt.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("New Text Layer"),
                    );

                    let rect_s = s_menu.clone();
                    let rect_p = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_new_rect")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                rect_s.update(cx, |s, cx| {
                                    let _ = s.add_rectangle_shape_layer(300.0, 200.0, None);
                                    cx.notify();
                                });
                                rect_p.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("New Rectangle Shape"),
                    );

                    let ell_s = s_menu.clone();
                    let ell_p = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_new_ellipse")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                ell_s.update(cx, |s, cx| {
                                    let _ = s.add_ellipse_shape_layer(150.0, 150.0, None);
                                    cx.notify();
                                });
                                ell_p.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("New Ellipse Shape"),
                    );

                    let new_null_s = s_menu.clone();
                    let new_null_p = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("timeline_ctx_new_null")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                new_null_s.update(cx, |s, cx| {
                                    let _ = s.add_null_layer(None);
                                    cx.notify();
                                });
                                new_null_p.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("New Null Layer"),
                    );

                    let has_empty_layer = s_menu.read(cx).layer_clipboard.is_some();
                    let s_epst = s_menu.clone();
                    let p_epst = p_close.clone();
                    let mut epst_item = div()
                        .id("timeline_ctx_paste_layer_empty")
                        .test_support()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .text_xs();
                    if has_empty_layer {
                        epst_item = epst_item
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_epst.update(cx, |s, cx| {
                                    let _ = s.paste_copied_layer();
                                    cx.notify();
                                });
                                p_epst.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            });
                    } else {
                        epst_item = epst_item
                            .text_color(cx.theme().muted_foreground)
                            .cursor_not_allowed();
                    }
                    menu_items = menu_items.child(epst_item.child("Paste Layer"));
                }
            }

            let p_cancel = p_close.clone();
            menu_items = menu_items.child(
                div()
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .hover(|s| s.bg(cx.theme().muted))
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        p_cancel.update(cx, |this, cx| {
                            this.close_context_menu();
                            cx.notify();
                        });
                    })
                    .child("Cancel"),
            );

            // Full transparent backdrop to auto-dismiss on outside click
            let p_tl_dismiss_bg = cx.entity().clone();
            let p_tl_dismiss_r = cx.entity().clone();
            let tl_backdrop = deferred(
                Positioner::corner(Anchor::TopLeft, point(px(0.), px(0.)))
                    .margin(px(0.))
                    .child(
                        div()
                            .id("timeline_context_menu_backdrop")
                            .test_support()
                            .size_full()
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                p_tl_dismiss_bg.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .on_mouse_down(MouseButton::Right, move |_event, _window, cx| {
                                p_tl_dismiss_r.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            }),
                    ),
            );
            root = root.child(tl_backdrop);

            // Cursor-anchored: opens exactly under the mouse (viewport
            // clamped), not at a fixed corner.
            let tl_menu_pos = ctx_menu.pos;
            let p_tl_out = cx.entity().clone();
            let context_menu_overlay = deferred(
                Positioner::corner(Anchor::TopLeft, tl_menu_pos)
                    .margin(px(8.))
                    .occlude()
                    .child(
                        div()
                            .id("timeline_context_menu")
                            .test_support()
                            .w(px(220.))
                            .max_h(px((window.bounds().size.height / px(1.0) - 16.0).max(120.0)))
                            .overflow_y_scroll()
                            .bg(cx.theme().background)
                            .border_1()
                            .border_color(cx.theme().border)
                            .rounded_md()
                            .shadow_lg()
                            .on_mouse_down_out(move |_event, _window, cx| {
                                p_tl_out.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child(menu_items),
                    ),
            );
            root = root.child(context_menu_overlay);
        }

        // Dropdown Overlay Logic: popups open directly above their
        // bottom-bar buttons (both lists are fixed 200x400).
        let win_w = window.bounds().size.width / px(1.0);
        let popup_spot = |pos: Option<(f32, f32)>| {
            let (x, y) = dropdown_above(win_w, pos);
            point(px(x), px(y))
        };
        if self.easing_dropdown_open {
            let p_tl_dismiss_bg = cx.entity().clone();
            let p_tl_dismiss_r = cx.entity().clone();
            let p_tl_out = cx.entity().clone();
            let tl_backdrop = deferred(
                Positioner::corner(Anchor::TopLeft, point(px(0.), px(0.))).child(
                    div()
                        .id("easing_dropdown_backdrop")
                        .size_full()
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            p_tl_dismiss_bg.update(cx, |this, cx| {
                                this.easing_dropdown_open = false;
                                cx.notify();
                            });
                        })
                        .on_mouse_down(MouseButton::Right, move |_event, _window, cx| {
                            p_tl_dismiss_r.update(cx, |this, cx| {
                                this.easing_dropdown_open = false;
                                cx.notify();
                            });
                        }),
                ),
            );
            root = root.child(tl_backdrop);

            let s_e = self.state.clone();
            let lid_opt = self.state.read(cx).selected_layer_id.clone();
            let focus_e = self.state.read(cx).spline_prop_path.clone();
            let mut list = v_flex().gap_0p5().p_1();

            let groups = [
                ("Standard", vec![EasingPreset::Linear, EasingPreset::Hold]),
                (
                    "Sine",
                    vec![
                        EasingPreset::SineIn,
                        EasingPreset::SineOut,
                        EasingPreset::SineInOut,
                    ],
                ),
                (
                    "Quad",
                    vec![
                        EasingPreset::QuadIn,
                        EasingPreset::QuadOut,
                        EasingPreset::QuadInOut,
                    ],
                ),
                (
                    "Cubic",
                    vec![
                        EasingPreset::CubicIn,
                        EasingPreset::CubicOut,
                        EasingPreset::CubicInOut,
                    ],
                ),
                (
                    "Quart",
                    vec![
                        EasingPreset::QuartIn,
                        EasingPreset::QuartOut,
                        EasingPreset::QuartInOut,
                    ],
                ),
                (
                    "Quint",
                    vec![
                        EasingPreset::QuintIn,
                        EasingPreset::QuintOut,
                        EasingPreset::QuintInOut,
                    ],
                ),
                (
                    "Expo",
                    vec![
                        EasingPreset::ExpoIn,
                        EasingPreset::ExpoOut,
                        EasingPreset::ExpoInOut,
                    ],
                ),
                (
                    "Circ",
                    vec![
                        EasingPreset::CircIn,
                        EasingPreset::CircOut,
                        EasingPreset::CircInOut,
                    ],
                ),
                (
                    "Back/Overshoot",
                    vec![
                        EasingPreset::BackIn,
                        EasingPreset::BackOut,
                        EasingPreset::BackInOut,
                    ],
                ),
                (
                    "Smooth",
                    vec![
                        EasingPreset::EasyEase,
                        EasingPreset::AppleDecel,
                        EasingPreset::Punchy,
                    ],
                ),
            ];

            for (group_name, presets) in groups {
                list = list.child(
                    div()
                        .text_xs()
                        .text_color(ae::dim())
                        .font_semibold()
                        .py_0p5()
                        .px_2()
                        .child(group_name),
                );
                for preset in presets {
                    let s_click = s_e.clone();
                    let l_click = lid_opt.clone();
                    let f_click = focus_e.clone();
                    let p_click = cx.entity().clone();
                    list = list.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                if let Some(ref lid) = l_click {
                                    s_click.update(cx, |s, cx| {
                                        s.checkpoint();
                                        s.set_layer_property_easing(lid, &f_click, preset);
                                        cx.notify();
                                    });
                                }
                                p_click.update(cx, |p, cx| {
                                    p.easing_dropdown_open = false;
                                    cx.notify();
                                });
                            })
                            .child(preset.label()),
                    );
                }
            }

            let dropdown = deferred(
                Positioner::corner(Anchor::TopLeft, popup_spot(self.ease_btn_pos))
                    .margin(px(8.))
                    .occlude()
                    .child(
                        div()
                            .id("easing_dropdown")
                            .w(px(200.))
                            .h(px(400.))
                            .overflow_y_scroll()
                            .bg(cx.theme().background)
                            .border_1()
                            .border_color(cx.theme().border)
                            .rounded_md()
                            .shadow_lg()
                            .on_mouse_down_out(move |_event, _window, cx| {
                                p_tl_out.update(cx, |this, cx| {
                                    this.easing_dropdown_open = false;
                                    cx.notify();
                                });
                            })
                            .child(list),
                    ),
            );
            root = root.child(dropdown);
        }

        if self.animation_dropdown_open {
            let p_tl_dismiss_bg = cx.entity().clone();
            let p_tl_dismiss_r = cx.entity().clone();
            let p_tl_out = cx.entity().clone();
            let tl_backdrop = deferred(
                Positioner::corner(Anchor::TopLeft, point(px(0.), px(0.))).child(
                    div()
                        .id("animation_dropdown_backdrop")
                        .size_full()
                        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                            p_tl_dismiss_bg.update(cx, |this, cx| {
                                this.animation_dropdown_open = false;
                                cx.notify();
                            });
                        })
                        .on_mouse_down(MouseButton::Right, move |_event, _window, cx| {
                            p_tl_dismiss_r.update(cx, |this, cx| {
                                this.animation_dropdown_open = false;
                                cx.notify();
                            });
                        }),
                ),
            );
            root = root.child(tl_backdrop);

            let s_e = self.state.clone();
            let lid_opt = self.state.read(cx).selected_layer_id.clone();
            let mut list = v_flex().gap_0p5().p_1();

            let groups = [
                (
                    "Entrance",
                    vec![
                        AnimationPreset::FadeIn,
                        AnimationPreset::SlideInUp,
                        AnimationPreset::SlideInDown,
                        AnimationPreset::SlideInLeft,
                        AnimationPreset::SlideInRight,
                        AnimationPreset::PopIn,
                        AnimationPreset::DropIn,
                        AnimationPreset::WhipIn,
                    ],
                ),
                (
                    "Exit",
                    vec![
                        AnimationPreset::FadeOut,
                        AnimationPreset::SlideOutUp,
                        AnimationPreset::SlideOutDown,
                        AnimationPreset::SlideOutLeft,
                        AnimationPreset::SlideOutRight,
                        AnimationPreset::ShrinkOut,
                        AnimationPreset::DropOut,
                    ],
                ),
                (
                    "Emphasis",
                    vec![
                        AnimationPreset::Pulse,
                        AnimationPreset::Shake,
                        AnimationPreset::Float,
                        AnimationPreset::Spin,
                        AnimationPreset::Flash,
                    ],
                ),
            ];

            for (group_name, presets) in groups {
                list = list.child(
                    div()
                        .text_xs()
                        .text_color(ae::dim())
                        .font_semibold()
                        .py_0p5()
                        .px_2()
                        .child(group_name),
                );
                for preset in presets {
                    let s_click = s_e.clone();
                    let l_click = lid_opt.clone();
                    let p_click = cx.entity().clone();
                    list = list.child(
                        div()
                            .cursor_pointer()
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                if let Some(ref lid) = l_click {
                                    s_click.update(cx, |s, cx| {
                                        s.apply_animation_preset(lid, preset);
                                        cx.notify();
                                    });
                                }
                                p_click.update(cx, |p, cx| {
                                    p.animation_dropdown_open = false;
                                    cx.notify();
                                });
                            })
                            .child(preset.label()),
                    );
                }
            }

            // --- Custom (user-saved) animation presets ---
            {
                let preset_input =
                    window.use_keyed_state("timeline_preset_name_input", cx, move |window, cx| {
                        cx.new(|cx| {
                            InputState::new(window, cx).placeholder("Name this animation...")
                        })
                    });
                let input_entity = preset_input.read(cx).clone();

                list = list.child(
                    div()
                        .text_xs()
                        .text_color(ae::dim())
                        .font_semibold()
                        .py_0p5()
                        .px_2()
                        .child("Custom"),
                );
                list = list.child(
                    div()
                        .px_1()
                        .py_0p5()
                        .child(Input::new(&input_entity).id("timeline_preset_name_input")),
                );
                let s_save = s_e.clone();
                let i_save = input_entity.clone();
                let l_save = lid_opt.clone();
                let p_save = cx.entity().clone();
                list = list.child(
                    div()
                        .cursor_pointer()
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .text_xs()
                        .text_color(cx.theme().accent_foreground)
                        .bg(cx.theme().accent)
                        .hover(|s| s.opacity(0.9))
                        .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                            let name = i_save.read(cx).value().trim().to_string();
                            if name.is_empty() {
                                return;
                            }
                            if let Some(ref lid) = l_save {
                                s_save.update(cx, |s, cx| {
                                    let note =
                                        match s.save_layer_animation_as_preset(lid, name.clone()) {
                                            Ok(n) => format!("Saved preset '{name}' ({n} tracks)"),
                                            Err(e) => format!("Preset error: {e}"),
                                        };
                                    // ponytail: reuse the app's single toast channel.
                                    s.property_link_toast = Some(note);
                                    cx.notify();
                                });
                            }
                            p_save.update(cx, |_, cx| cx.notify());
                        })
                        .child("Save Current Animation"),
                );

                let user_presets: Vec<String> = self
                    .state
                    .read(cx)
                    .user_animation_presets
                    .iter()
                    .map(|p| p.name.clone())
                    .collect();
                if user_presets.is_empty() {
                    list = list.child(
                        div()
                            .px_2()
                            .py_0p5()
                            .text_xs()
                            .text_color(ae::dim())
                            .child("Animate a layer, then save it here."),
                    );
                }
                for (idx, pname) in user_presets.into_iter().enumerate() {
                    let s_apply = s_e.clone();
                    let l_apply = lid_opt.clone();
                    let p_apply = cx.entity().clone();
                    let s_del = s_e.clone();
                    let p_del = cx.entity().clone();
                    list = list.child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .text_xs()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .child(
                                div()
                                    .cursor_pointer()
                                    .flex_1()
                                    .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                        if let Some(ref lid) = l_apply {
                                            s_apply.update(cx, |s, cx| {
                                                s.apply_user_preset(lid, idx);
                                                cx.notify();
                                            });
                                        }
                                        p_apply.update(cx, |p, cx| {
                                            p.animation_dropdown_open = false;
                                            cx.notify();
                                        });
                                    })
                                    .child(pname.clone()),
                            )
                            .child(
                                div()
                                    .cursor_pointer()
                                    .text_color(ae::dim())
                                    .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                        s_del.update(cx, |s, cx| {
                                            s.delete_user_preset(idx);
                                            cx.notify();
                                        });
                                        p_del.update(cx, |_, cx| cx.notify());
                                    })
                                    .child("×"),
                            ),
                    );
                }
            }

            let dropdown = deferred(
                Positioner::corner(Anchor::TopLeft, popup_spot(self.anim_btn_pos))
                    .margin(px(8.))
                    .occlude()
                    .child(
                        div()
                            .id("animation_dropdown")
                            .w(px(200.))
                            .h(px(400.))
                            .overflow_y_scroll()
                            .bg(cx.theme().background)
                            .border_1()
                            .border_color(cx.theme().border)
                            .rounded_md()
                            .shadow_lg()
                            .on_mouse_down_out(move |_event, _window, cx| {
                                p_tl_out.update(cx, |this, cx| {
                                    this.animation_dropdown_open = false;
                                    cx.notify();
                                });
                            })
                            .child(list),
                    ),
            );
            root = root.child(dropdown);
        }

        root
    }
}

impl BasePanel for TimelinePanel {
    fn panel_name(&self) -> &'static str {
        "timeline"
    }
}

impl Panel for TimelinePanel {
    fn tab_name(&self, _cx: &App) -> Option<SharedString> {
        Some("Timeline".into())
    }

    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        "Timeline"
    }

    fn inner_padding(&self, _cx: &App) -> bool {
        false
    }
}
