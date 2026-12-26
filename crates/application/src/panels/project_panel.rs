// Split from panels.rs (Phase 3): shared helpers stay in mod.rs.
use super::*;
use crate::state::EditorState;
use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex, Positioner, StyledExt, TestSupportExt};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::ActiveTheme;
use project::{Color, LayerSource};

pub struct ProjectPanel {
    focus_handle: FocusHandle,
    state: Entity<EditorState>,
    _subscription: Subscription,
    pub context_menu: Option<ProjectContextMenuTarget>,
    /// Window-space cursor position where the context menu was requested.
    /// Rendered through `deferred` + `Positioner` so the menu opens exactly
    /// under the mouse instead of at a fixed corner.
    pub menu_pos: Option<Point<Pixels>>,
    pub filter: ProjectFilterType,
    pub sort_mode: ProjectSortMode,
    pub sort_ascending: bool,
    pub search_query: String,
    pub selected_item: Option<ProjectSelection>,
    /// List rows vs thumbnail grid cards.
    pub view_mode: ProjectViewMode,
    /// "New Composition" dialog state (After Effects-style).
    pub show_new_comp: bool,
    pub show_interpret_dialog: bool,
    pub nc_name: String,
    pub nc_w: u32,
    pub nc_h: u32,
    pub nc_fps: f64,
    pub nc_dur: f64,
    /// 0 = Black, 1 = White, 2 = Transparent, 3 = Dark Gray.
    pub nc_bg: u8,
    pub nc_preset_open: bool,
    pub nc_preset_idx: usize,
    pub last_project_fp: (usize, usize, String, Option<usize>),
}

impl ProjectPanel {
    pub fn new(state: Entity<EditorState>, cx: &mut Context<Self>) -> Self {
        let last_project_fp = {
            let s = state.read(cx);
            (
                s.project.compositions.len(),
                s.project.assets.len(),
                s.active_comp_id.clone(),
                s.active_composition().map(|c| c.layers.len()),
            )
        };
        let _subscription = cx.observe(&state, |this, state, cx| {
            let fp = {
                let s = state.read(cx);
                (
                    s.project.compositions.len(),
                    s.project.assets.len(),
                    s.active_comp_id.clone(),
                    s.active_composition().map(|c| c.layers.len()),
                )
            };
            if this.last_project_fp != fp {
                this.last_project_fp = fp;
                cx.notify();
            }
        });
        Self {
            focus_handle: cx.focus_handle(),
            state,
            _subscription,
            context_menu: None,
            menu_pos: None,
            filter: ProjectFilterType::All,
            sort_mode: ProjectSortMode::Name,
            sort_ascending: true,
            search_query: String::new(),
            selected_item: None,
            view_mode: ProjectViewMode::List,
            show_new_comp: false,
            show_interpret_dialog: false,
            nc_name: "Comp 1".to_string(),
            nc_w: 1920,
            nc_h: 1080,
            nc_fps: 30.0,
            nc_dur: 10.0,
            nc_bg: 2,
            nc_preset_open: false,
            nc_preset_idx: 0,
            last_project_fp,
        }
    }

    pub fn standalone(cx: &mut Context<Self>) -> Self {
        let state = cx.new(|_| EditorState::new());
        Self::new(state, cx)
    }

    pub fn open_context_menu(&mut self, target: ProjectContextMenuTarget, pos: Point<Pixels>) {
        self.context_menu = Some(target);
        self.menu_pos = Some(pos);
    }

    pub fn close_context_menu(&mut self) {
        self.context_menu = None;
        self.menu_pos = None;
    }

    /// After Effects-style "New Composition" dialog: size presets (aspect
    /// ratio), frame rate, duration, and background color. The composition
    /// becomes active on Create.
    /// After Effects-style "New Composition" dialog: flexible user-editable
    /// resolution (width & height with nudge steppers & presets), frame rate
    /// (with nudge steppers & standard broadcast/animation presets), duration
    /// (with steppers & presets), composition name, and background color.
    fn render_new_comp_dialog(
        &self,
        panel: &Entity<ProjectPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let nc_inputs = window.use_keyed_state("nc_dialog_inputs", cx, |window, cx| {
            let name = cx.new(|cx| {
                let mut st = InputState::new(window, cx);
                st.set_value("Comp 1", window, cx);
                st
            });
            let width = cx.new(|cx| {
                let mut st = InputState::new(window, cx);
                st.set_value("1920", window, cx);
                st
            });
            let height = cx.new(|cx| {
                let mut st = InputState::new(window, cx);
                st.set_value("1080", window, cx);
                st
            });
            let fps = cx.new(|cx| {
                let mut st = InputState::new(window, cx);
                st.set_value("30", window, cx);
                st
            });
            let duration = cx.new(|cx| {
                let mut st = InputState::new(window, cx);
                st.set_value("10.0", window, cx);
                st
            });
            NewCompDialogInputs {
                name,
                width,
                height,
                fps,
                duration,
            }
        });

        let name_inp = nc_inputs.read(cx).name.clone();
        let w_inp = nc_inputs.read(cx).width.clone();
        let h_inp = nc_inputs.read(cx).height.clone();
        let fps_inp = nc_inputs.read(cx).fps.clone();
        let dur_inp = nc_inputs.read(cx).duration.clone();

        // Sync inputs if not focused
        let name_focused = name_inp.read(cx).focus_handle(cx).is_focused(window);
        let w_focused = w_inp.read(cx).focus_handle(cx).is_focused(window);
        let h_focused = h_inp.read(cx).focus_handle(cx).is_focused(window);
        let fps_focused = fps_inp.read(cx).focus_handle(cx).is_focused(window);
        let dur_focused = dur_inp.read(cx).focus_handle(cx).is_focused(window);

        if !name_focused {
            let cur = name_inp.read(cx).value();
            if cur != self.nc_name.as_str() {
                name_inp.update(cx, |inp, cx| inp.set_value(&self.nc_name, window, cx));
            }
        }
        if !w_focused {
            let cur = w_inp.read(cx).value();
            let target = self.nc_w.to_string();
            if cur != target.as_str() {
                w_inp.update(cx, |inp, cx| inp.set_value(&target, window, cx));
            }
        }
        if !h_focused {
            let cur = h_inp.read(cx).value();
            let target = self.nc_h.to_string();
            if cur != target.as_str() {
                h_inp.update(cx, |inp, cx| inp.set_value(&target, window, cx));
            }
        }
        if !fps_focused {
            let cur = fps_inp.read(cx).value();
            let target = if (self.nc_fps - self.nc_fps.round()).abs() < 1e-3 {
                format!("{:.0}", self.nc_fps)
            } else {
                format!("{:.2}", self.nc_fps)
            };
            if cur != target.as_str() {
                fps_inp.update(cx, |inp, cx| inp.set_value(&target, window, cx));
            }
        }
        if !dur_focused {
            let cur = dur_inp.read(cx).value();
            let target = format!("{:.1}", self.nc_dur);
            if cur != target.as_str() {
                dur_inp.update(cx, |inp, cx| inp.set_value(&target, window, cx));
            }
        }

        // Active preset name for the Combobox trigger
        let matched_preset = COMP_PRESET_DEFS.iter().position(|p| {
            p.width == self.nc_w && p.height == self.nc_h && (p.fps - self.nc_fps).abs() < 0.01
        });
        let combobox_label = match matched_preset {
            Some(idx) => COMP_PRESET_DEFS[idx].name,
            None => "Custom Settings",
        };

        let p_toggle_preset = panel.clone();
        let preset_combobox_trigger = div()
            .id("nc_preset_combobox")
            .test_support()
            .cursor_pointer()
            .w_full()
            .px_2p5()
            .py_1p5()
            .rounded_sm()
            .bg(cx.theme().secondary)
            .border_1()
            .border_color(cx.theme().border)
            .hover(|s| s.border_color(cx.theme().primary))
            .flex()
            .justify_between()
            .items_center()
            .text_xs()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .font_semibold()
                            .text_color(cx.theme().primary)
                            .child("Preset:"),
                    )
                    .child(
                        div()
                            .text_color(cx.theme().foreground)
                            .child(combobox_label),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(if self.nc_preset_open { "▲" } else { "▼" }),
            )
            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                p_toggle_preset.update(cx, |this, cx| {
                    this.nc_preset_open = !this.nc_preset_open;
                    cx.notify();
                });
            });

        let mut preset_dropdown_list = v_flex()
            .id("nc_preset_dropdown")
            .test_support()
            .w_full()
            .max_h(px(180.))
            .overflow_y_scroll()
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_sm()
            .shadow_md()
            .p_1()
            .gap_0p5();

        for (idx, pdef) in COMP_PRESET_DEFS.iter().enumerate() {
            let is_sel = matched_preset == Some(idx);
            let p_pick = panel.clone();
            let p_def = *pdef;
            preset_dropdown_list = preset_dropdown_list.child(
                div()
                    .id(SharedString::from(format!("nc_preset_item_{idx}")))
                    .test_support()
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .text_xs()
                    .bg(if is_sel {
                        cx.theme().primary
                    } else {
                        cx.theme().background
                    })
                    .text_color(if is_sel {
                        cx.theme().primary_foreground
                    } else {
                        cx.theme().foreground
                    })
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .child(pdef.name)
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        p_pick.update(cx, |this, cx| {
                            this.nc_w = p_def.width;
                            this.nc_h = p_def.height;
                            this.nc_fps = p_def.fps;
                            this.nc_dur = p_def.duration;
                            this.nc_preset_idx = idx;
                            this.nc_preset_open = false;
                            cx.notify();
                        });
                    }),
            );
        }

        // Quick Name presets chips
        let name_presets = [
            "Comp 1",
            "Main Comp",
            "Reel / Short",
            "Social Square",
            "4K Master",
        ];
        let mut name_chips = h_flex().gap_1().items_center().flex_wrap();
        for &preset in &name_presets {
            let p_name = panel.clone();
            name_chips = name_chips.child(
                div()
                    .id(SharedString::from(format!("nc_name_preset_{preset}")))
                    .test_support()
                    .cursor_pointer()
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(cx.theme().muted)
                    .text_color(cx.theme().muted_foreground)
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .text_xs()
                    .child(preset)
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        p_name.update(cx, |this, cx| {
                            this.nc_name = preset.to_string();
                            cx.notify();
                        });
                    }),
            );
        }

        // Custom resolution steppers
        let p_w_sub100 = panel.clone();
        let p_w_sub10 = panel.clone();
        let p_w_add10 = panel.clone();
        let p_w_add100 = panel.clone();
        let p_h_sub100 = panel.clone();
        let p_h_sub10 = panel.clone();
        let p_h_add10 = panel.clone();
        let p_h_add100 = panel.clone();
        let p_swap = panel.clone();

        // Custom FPS steppers
        let p_fps_sub1 = panel.clone();
        let p_fps_sub01 = panel.clone();
        let p_fps_add01 = panel.clone();
        let p_fps_add1 = panel.clone();

        // Custom Duration steppers
        let p_dur_sub5 = panel.clone();
        let p_dur_sub1 = panel.clone();
        let p_dur_add1 = panel.clone();
        let p_dur_add5 = panel.clone();

        // Quick FPS buttons
        let fps_quick: &[(f64, &str)] = &[
            (23.976, "23.98"),
            (24.0, "24"),
            (25.0, "25"),
            (29.97, "29.97"),
            (30.0, "30"),
            (50.0, "50"),
            (59.94, "59.94"),
            (60.0, "60"),
        ];
        let mut fps_quick_row = h_flex().gap_1().items_center().flex_wrap();
        for (f, label) in fps_quick {
            let f = *f;
            let sel = (self.nc_fps - f).abs() < 0.005;
            let p_pick = panel.clone();
            fps_quick_row = fps_quick_row.child(
                div()
                    .id(SharedString::from(format!("nc_fps_{f}")))
                    .test_support()
                    .cursor_pointer()
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(if sel {
                        cx.theme().primary
                    } else {
                        cx.theme().muted
                    })
                    .text_color(if sel {
                        cx.theme().primary_foreground
                    } else {
                        cx.theme().muted_foreground
                    })
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .text_xs()
                    .child(*label)
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        p_pick.update(cx, |this, cx| {
                            this.nc_fps = f;
                            cx.notify();
                        });
                    }),
            );
        }

        // Quick Duration buttons
        let dur_quick: &[(f64, &str)] = &[
            (5.0, "5s"),
            (10.0, "10s"),
            (15.0, "15s"),
            (30.0, "30s"),
            (60.0, "1m"),
            (120.0, "2m"),
        ];
        let mut dur_quick_row = h_flex().gap_1().items_center().flex_wrap();
        for (d, label) in dur_quick {
            let d = *d;
            let sel = (self.nc_dur - d).abs() < 1e-4;
            let p_pick = panel.clone();
            dur_quick_row = dur_quick_row.child(
                div()
                    .id(SharedString::from(format!("nc_dur_{d}")))
                    .test_support()
                    .cursor_pointer()
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(if sel {
                        cx.theme().primary
                    } else {
                        cx.theme().muted
                    })
                    .text_color(if sel {
                        cx.theme().primary_foreground
                    } else {
                        cx.theme().muted_foreground
                    })
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .text_xs()
                    .child(*label)
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        p_pick.update(cx, |this, cx| {
                            this.nc_dur = d;
                            cx.notify();
                        });
                    }),
            );
        }

        // Background options
        let bg_opts: &[(u8, &str)] = &[
            (0, "Black"),
            (1, "White"),
            (2, "Transparent"),
            (3, "Dark Gray"),
        ];
        let mut bg_row = h_flex().gap_1().items_center().flex_wrap();
        for (b, label) in bg_opts {
            let (b, label) = (*b, *label);
            let sel = self.nc_bg == b;
            let p_pick = panel.clone();
            bg_row = bg_row.child(
                div()
                    .id(SharedString::from(format!("nc_bg_{b}")))
                    .test_support()
                    .cursor_pointer()
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .bg(if sel {
                        cx.theme().primary
                    } else {
                        cx.theme().muted
                    })
                    .text_color(if sel {
                        cx.theme().primary_foreground
                    } else {
                        cx.theme().muted_foreground
                    })
                    .hover(|s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .text_xs()
                    .child(label)
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        p_pick.update(cx, |this, cx| {
                            this.nc_bg = b;
                            cx.notify();
                        });
                    }),
            );
        }

        let bg_name = match self.nc_bg {
            1 => "White",
            2 => "Transparent",
            3 => "Dark Gray",
            _ => "Black",
        };
        let frames_total = (self.nc_dur * self.nc_fps).round() as u64;
        let summary = format!(
            "\"{}\" • {}×{} • {:.2} fps • {:.1}s ({} frames) • {bg_name}",
            self.nc_name, self.nc_w, self.nc_h, self.nc_fps, self.nc_dur, frames_total
        );

        let p_create = panel.clone();
        let s_create = self.state.clone();
        let (cw_fb, ch_fb, cfps_fb, cdur_fb, cbg) =
            (self.nc_w, self.nc_h, self.nc_fps, self.nc_dur, self.nc_bg);
        let name_inp_create = name_inp.clone();
        let w_inp_create = w_inp.clone();
        let h_inp_create = h_inp.clone();
        let fps_inp_create = fps_inp.clone();
        let dur_inp_create = dur_inp.clone();

        let p_cancel = panel.clone();
        let p_dismiss_bg = panel.clone();
        let p_dismiss_r = panel.clone();

        div()
            .id("new_comp_modal_overlay")
            .test_support()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("nc_backdrop")
                    .test_support()
                    .absolute()
                    .inset_0()
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        p_dismiss_bg.update(cx, |this, cx| {
                            this.show_new_comp = false;
                            cx.notify();
                        });
                    })
                    .on_mouse_down(MouseButton::Right, move |_event, _window, cx| {
                        p_dismiss_r.update(cx, |this, cx| {
                            this.show_new_comp = false;
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .id("new_comp_dialog")
                    .test_support()
                    .occlude()
                    .absolute()
                    .top(px(30.))
                    .left(px(12.))
                    .right(px(12.))
                    .max_h(px(500.))
                    .overflow_y_scroll()
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_md()
                    .shadow_lg()
                    .p_3()
                    .child(
                        v_flex()
                            .gap_2p5()
                            .child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .child(div().font_semibold().text_sm().child("New Composition"))
                                    .child(
                                        div()
                                            .id("nc_close_x")
                                            .test_support()
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .hover(|s| s.text_color(cx.theme().foreground))
                                            .child("✕")
                                            .on_mouse_down(MouseButton::Left, {
                                                let p = panel.clone();
                                                move |_event, _window, cx| {
                                                    p.update(cx, |this, cx| {
                                                        this.show_new_comp = false;
                                                        cx.notify();
                                                    });
                                                }
                                            }),
                                    ),
                            )
                            // 1. Presets Combobox
                            .child({
                                let mut sec = v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Preset (Dropdown)"),
                                    )
                                    .child(preset_combobox_trigger);
                                if self.nc_preset_open {
                                    sec = sec.child(preset_dropdown_list);
                                }
                                sec
                            })
                            // 2. Custom Composition Name
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Composition Name"),
                                    )
                                    .child(Input::new(&name_inp).id("nc_name_input").w_full())
                                    .child(name_chips),
                            )
                            // 3. Custom Dimensions (Width & Height)
                            .child(
                                v_flex()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Custom Dimensions"),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(50.))
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("Width:"),
                                            )
                                            .child(Input::new(&w_inp).id("nc_w_input").w(px(80.)))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("px"),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_w_sub_100")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("-100")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_w_sub100.update(cx, |this, cx| {
                                                                this.nc_w = this
                                                                    .nc_w
                                                                    .saturating_sub(100)
                                                                    .max(16);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_w_sub_10")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("-10")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_w_sub10.update(cx, |this, cx| {
                                                                this.nc_w = this
                                                                    .nc_w
                                                                    .saturating_sub(10)
                                                                    .max(16);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_w_add_10")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("+10")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_w_add10.update(cx, |this, cx| {
                                                                this.nc_w =
                                                                    (this.nc_w + 10).min(16384);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_w_add_100")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("+100")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_w_add100.update(cx, |this, cx| {
                                                                this.nc_w =
                                                                    (this.nc_w + 100).min(16384);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(50.))
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("Height:"),
                                            )
                                            .child(Input::new(&h_inp).id("nc_h_input").w(px(80.)))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("px"),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_h_sub_100")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("-100")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_h_sub100.update(cx, |this, cx| {
                                                                this.nc_h = this
                                                                    .nc_h
                                                                    .saturating_sub(100)
                                                                    .max(16);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_h_sub_10")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("-10")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_h_sub10.update(cx, |this, cx| {
                                                                this.nc_h = this
                                                                    .nc_h
                                                                    .saturating_sub(10)
                                                                    .max(16);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_h_add_10")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("+10")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_h_add10.update(cx, |this, cx| {
                                                                this.nc_h =
                                                                    (this.nc_h + 10).min(16384);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_h_add_100")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("+100")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_h_add100.update(cx, |this, cx| {
                                                                this.nc_h =
                                                                    (this.nc_h + 100).min(16384);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_swap_wh")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| {
                                                        s.bg(cx.theme().primary).text_color(
                                                            cx.theme().primary_foreground,
                                                        )
                                                    })
                                                    .text_xs()
                                                    .child("⇄ Swap")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_swap.update(cx, |this, cx| {
                                                                std::mem::swap(
                                                                    &mut this.nc_w,
                                                                    &mut this.nc_h,
                                                                );
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            ),
                                    ),
                            )
                            // 4. Custom Frame Rate
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Custom Frame Rate"),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(50.))
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("FPS:"),
                                            )
                                            .child(
                                                Input::new(&fps_inp).id("nc_fps_input").w(px(80.)),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("fps"),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_fps_sub_1")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("-1")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_fps_sub1.update(cx, |this, cx| {
                                                                this.nc_fps =
                                                                    (this.nc_fps - 1.0).max(1.0);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_fps_sub_01")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("-0.1")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_fps_sub01.update(cx, |this, cx| {
                                                                this.nc_fps =
                                                                    (this.nc_fps - 0.1).max(1.0);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_fps_add_01")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("+0.1")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_fps_add01.update(cx, |this, cx| {
                                                                this.nc_fps =
                                                                    (this.nc_fps + 0.1).min(240.0);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_fps_add_1")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("+1")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_fps_add1.update(cx, |this, cx| {
                                                                this.nc_fps =
                                                                    (this.nc_fps + 1.0).min(240.0);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            ),
                                    )
                                    .child(fps_quick_row),
                            )
                            // 5. Custom Duration
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Custom Duration"),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(50.))
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("Duration:"),
                                            )
                                            .child(
                                                Input::new(&dur_inp).id("nc_dur_input").w(px(80.)),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("sec"),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_dur_sub_5")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("-5s")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_dur_sub5.update(cx, |this, cx| {
                                                                this.nc_dur =
                                                                    (this.nc_dur - 5.0).max(0.1);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_dur_sub_1")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("-1s")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_dur_sub1.update(cx, |this, cx| {
                                                                this.nc_dur =
                                                                    (this.nc_dur - 1.0).max(0.1);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_dur_add_1")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("+1s")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_dur_add1.update(cx, |this, cx| {
                                                                this.nc_dur =
                                                                    (this.nc_dur + 1.0).min(3600.0);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("nc_dur_add_5")
                                                    .test_support()
                                                    .cursor_pointer()
                                                    .px_1()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(cx.theme().muted)
                                                    .hover(|s| s.bg(cx.theme().accent))
                                                    .text_xs()
                                                    .child("+5s")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_event, _window, cx| {
                                                            p_dur_add5.update(cx, |this, cx| {
                                                                this.nc_dur =
                                                                    (this.nc_dur + 5.0).min(3600.0);
                                                                cx.notify();
                                                            });
                                                        },
                                                    ),
                                            ),
                                    )
                                    .child(dur_quick_row),
                            )
                            // 6. Background
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("Background Color"),
                                    )
                                    .child(bg_row),
                            )
                            // Summary
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().primary)
                                    .font_semibold()
                                    .child(summary),
                            )
                            // Create & Cancel Buttons
                            .child(
                                h_flex()
                                    .gap_2()
                                    .justify_end()
                                    .child(
                                        div()
                                            .id("nc_create")
                                            .test_support()
                                            .cursor_pointer()
                                            .px_3()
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
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                move |_event, _window, cx| {
                                                    let bg = match cbg {
                                                        1 => Color::WHITE,
                                                        2 => Color::TRANSPARENT,
                                                        3 => Color::from_rgba_u8(38, 38, 38, 255),
                                                        _ => Color::BLACK,
                                                    };
                                                    let final_name = {
                                                        let val = name_inp_create
                                                            .read(cx)
                                                            .value()
                                                            .trim()
                                                            .to_string();
                                                        if val.is_empty() {
                                                            "Comp 1".to_string()
                                                        } else {
                                                            val
                                                        }
                                                    };
                                                    let w = w_inp_create
                                                        .read(cx)
                                                        .value()
                                                        .trim()
                                                        .parse::<u32>()
                                                        .unwrap_or(cw_fb)
                                                        .clamp(16, 16384);
                                                    let h = h_inp_create
                                                        .read(cx)
                                                        .value()
                                                        .trim()
                                                        .parse::<u32>()
                                                        .unwrap_or(ch_fb)
                                                        .clamp(16, 16384);
                                                    let fps = fps_inp_create
                                                        .read(cx)
                                                        .value()
                                                        .trim()
                                                        .parse::<f64>()
                                                        .unwrap_or(cfps_fb)
                                                        .clamp(1.0, 240.0);
                                                    let dur = dur_inp_create
                                                        .read(cx)
                                                        .value()
                                                        .trim()
                                                        .parse::<f64>()
                                                        .unwrap_or(cdur_fb)
                                                        .clamp(0.1, 3600.0);

                                                    s_create.update(cx, |s, cx| {
                                                        let _ = s.add_composition(
                                                            &final_name,
                                                            w,
                                                            h,
                                                            fps,
                                                            dur,
                                                            bg,
                                                        );
                                                        cx.notify();
                                                    });
                                                    p_create.update(cx, |this, cx| {
                                                        this.show_new_comp = false;
                                                        cx.notify();
                                                    });
                                                },
                                            )
                                            .child("Create"),
                                    )
                                    .child(
                                        div()
                                            .id("nc_cancel")
                                            .test_support()
                                            .cursor_pointer()
                                            .px_3()
                                            .py_1()
                                            .rounded_sm()
                                            .bg(cx.theme().muted)
                                            .text_color(cx.theme().muted_foreground)
                                            .text_xs()
                                            .hover(|s| {
                                                s.bg(cx.theme().accent)
                                                    .text_color(cx.theme().accent_foreground)
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                move |_event, _window, cx| {
                                                    p_cancel.update(cx, |this, cx| {
                                                        this.show_new_comp = false;
                                                        cx.notify();
                                                    });
                                                },
                                            )
                                            .child("Cancel"),
                                    ),
                            ),
                    ),
            )
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn state(&self) -> &Entity<EditorState> {
        &self.state
    }

    fn render_interpret_dialog(
        &self,
        panel: &Entity<ProjectPanel>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p_close = panel.clone();
        let state = self.state.read(cx);

        let (title, path_str, size_str, dims_str, fps_str, dur_str) = match &self.selected_item {
            Some(ProjectSelection::Asset(aid)) => {
                if let Some(asset) = state.project.get_asset(aid) {
                    let sz = std::fs::metadata(&asset.path).map(|m| m.len()).unwrap_or(0);
                    let dims = image::image_dimensions(&asset.path).ok();
                    let (w, h) = dims.unwrap_or((1920, 1080));
                    (
                        asset.name.clone(),
                        asset.path.to_string_lossy().to_string(),
                        format_file_size(sz),
                        format!("{w} × {h}"),
                        "25.00 fps".to_string(),
                        "00:00:23:14".to_string(),
                    )
                } else {
                    (
                        "Asset".to_string(),
                        "—".to_string(),
                        "—".to_string(),
                        "—".to_string(),
                        "—".to_string(),
                        "—".to_string(),
                    )
                }
            }
            Some(ProjectSelection::Composition(cid)) => {
                if let Some(comp) = state.project.compositions.iter().find(|c| &c.id == cid) {
                    (
                        comp.name.clone(),
                        format!("Project Internal Comp ({})", comp.id),
                        "—".to_string(),
                        format!("{} × {}", comp.width, comp.height),
                        format!("{:.2} fps", comp.frame_rate),
                        format!("{:.2} s", comp.duration),
                    )
                } else {
                    (
                        "Comp".to_string(),
                        "—".to_string(),
                        "—".to_string(),
                        "—".to_string(),
                        "—".to_string(),
                        "—".to_string(),
                    )
                }
            }
            _ => {
                if let Some(comp) = state.active_composition() {
                    (
                        comp.name.clone(),
                        format!("Active Composition ({})", comp.id),
                        "—".to_string(),
                        format!("{} × {}", comp.width, comp.height),
                        format!("{:.2} fps", comp.frame_rate),
                        format!("{:.2} s", comp.duration),
                    )
                } else {
                    (
                        "Project Item".to_string(),
                        "—".to_string(),
                        "—".to_string(),
                        "—".to_string(),
                        "—".to_string(),
                        "—".to_string(),
                    )
                }
            }
        };

        div()
            .absolute()
            .inset_0()
            .bg(ae::scrim())
            .flex()
            .items_center()
            .justify_center()
            .child(
                v_flex()
                    .w(px(380.))
                    .p_4()
                    .rounded_lg()
                    .bg(ae::c18181b())
                    .border_1()
                    .border_color(ae::c2b2b30())
                    .shadow_xl()
                    .gap_3()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(icon_box_color(IconName::Info, ae::fog()))
                                    .child(
                                        div()
                                            .font_bold()
                                            .text_sm()
                                            .text_color(ae::paper())
                                            .child("Footage Properties & Interpret"),
                                    ),
                            )
                            .child(
                                div()
                                    .cursor_pointer()
                                    .p_1()
                                    .rounded_sm()
                                    .text_color(ae::smoke())
                                    .hover(|s| s.bg(ae::c27272b()).text_color(ae::white()))
                                    .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                        p_close.update(cx, |this, cx| {
                                            this.show_interpret_dialog = false;
                                            cx.notify();
                                        });
                                    })
                                    .child(icon_box(IconName::X)),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_2()
                            .p_3()
                            .rounded_md()
                            .bg(ae::c141416())
                            .border_1()
                            .border_color(ae::gunmetal())
                            .child(
                                h_flex()
                                    .justify_between()
                                    .child(div().text_xs().text_color(ae::smoke()).child("Name:"))
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(ae::paper())
                                            .child(title),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .child(
                                        div().text_xs().text_color(ae::smoke()).child("File Size:"),
                                    )
                                    .child(div().text_xs().text_color(ae::paper()).child(size_str)),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(ae::smoke())
                                            .child("Dimensions:"),
                                    )
                                    .child(div().text_xs().text_color(ae::paper()).child(dims_str)),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(ae::smoke())
                                            .child("Frame Rate:"),
                                    )
                                    .child(div().text_xs().text_color(ae::paper()).child(fps_str)),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .child(
                                        div().text_xs().text_color(ae::smoke()).child("Duration:"),
                                    )
                                    .child(div().text_xs().text_color(ae::paper()).child(dur_str)),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(ae::smoke())
                                            .child("Pixel Aspect Ratio:"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(ae::paper())
                                            .child("1.00 (Square Pixels)"),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(ae::smoke())
                                            .child("Alpha Channel:"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(ae::paper())
                                            .child("Straight / Premultiplied"),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        div().text_xs().text_color(ae::smoke()).child("File Path:"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(ae::steel())
                                            .truncate()
                                            .child(path_str),
                                    ),
                            ),
                    )
                    .child(h_flex().justify_end().gap_2().child({
                        let p_ok = panel.clone();
                        div()
                            .cursor_pointer()
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .bg(ae::haze())
                            .text_color(ae::on_neutral())
                            .text_xs()
                            .font_semibold()
                            .hover(|s| s.opacity(0.9))
                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                p_ok.update(cx, |this, cx| {
                                    this.show_interpret_dialog = false;
                                    cx.notify();
                                });
                            })
                            .child("OK")
                    })),
            )
    }
}

impl EventEmitter<PanelEvent> for ProjectPanel {}

impl Focusable for ProjectPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Wrap bin items into a thumbnail grid (grid view mode).
fn project_grid_wrap(items: Vec<AnyElement>) -> AnyElement {
    h_flex()
        .flex_wrap()
        .gap_2()
        .p_1()
        .children(items)
        .into_any_element()
}

pub struct ProjectItemRow {
    pub name: String,
    pub type_name: String,
    pub type_color: Rgba,
    pub badge: String,
    pub size_bytes: u64,
    pub size_formatted: String,
    pub fps_display: String,
    pub icon: IconName,
    pub icon_color: Rgba,
    pub selection: ProjectSelection,
    pub path: Option<std::path::PathBuf>,
    pub dimensions: Option<(u32, u32)>,
    pub duration_str: Option<String>,
}

fn project_grid_card(
    row: &ProjectItemRow,
    selected: &Option<ProjectSelection>,
    panel: &Entity<ProjectPanel>,
    _cx: &App,
) -> AnyElement {
    let is_selected = selected.as_ref() == Some(&row.selection);
    let p_select = panel.clone();
    let sel = row.selection.clone();
    let row_id = match &row.selection {
        ProjectSelection::Composition(cid) => format!("project_comp_item_{cid}"),
        ProjectSelection::Asset(aid) => format!("project_asset_item_{aid}"),
        ProjectSelection::Solid(sid) => format!("project_solid_item_{sid}"),
        ProjectSelection::Adjustment(lid) => format!("project_adjustment_item_{lid}"),
        ProjectSelection::Generator(gid) => format!("project_generator_item_{gid}"),
    };

    v_flex()
        .id(SharedString::from(row_id))
        .test_support()
        .w(px(104.))
        .p_2()
        .gap_1()
        .rounded_md()
        .text_xs()
        .items_center()
        .bg(if is_selected {
            ae::span()
        } else {
            ae::control()
        })
        .border_1()
        .border_color(if is_selected {
            ae::accent()
        } else {
            ae::border()
        })
        .text_color(ae::white())
        .hover(|s| s.bg(ae::hover()))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
            p_select.update(cx, |this, cx| {
                this.selected_item = Some(sel.clone());
                cx.notify();
            });
        })
        .child({
            if let (Some(p), IconName::Image) = (&row.path, row.icon) {
                gpui::img(p.clone())
                    .w(px(56.))
                    .h(px(56.))
                    .rounded_sm()
                    .into_any_element()
            } else {
                div()
                    .w(px(56.))
                    .h(px(56.))
                    .rounded_sm()
                    .bg(ae::c121214())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon_box_size(row.icon, 24.).text_color(row.icon_color))
                    .into_any_element()
            }
        })
        .child(
            div()
                .font_semibold()
                .truncate()
                .w_full()
                .text_center()
                .child(row.name.clone()),
        )
        .child(div().text_color(ae::smoke()).child(row.type_name.clone()))
        .into_any_element()
}

impl Render for ProjectPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Retain live search input
        let panel_for_search = cx.entity().clone();
        let search_input = window.use_keyed_state("project_search_input", cx, move |window, cx| {
            let input =
                cx.new(|cx| InputState::new(window, cx).placeholder("Search project assets.."));
            let subscription = cx.subscribe(&input, move |_, input, event: &InputEvent, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let value = input.read(cx).value().to_string();
                panel_for_search.update(cx, |this, cx| {
                    this.search_query = value;
                    cx.notify();
                });
            });
            (input, subscription)
        });

        let state = self.state.read(cx);
        let comp_opt = state.active_composition();
        let add_state = self.state.clone();
        let del_state = self.state.clone();
        let import_state = self.state.clone();

        // 1. Gather all real project items
        let mut all_rows: Vec<ProjectItemRow> = Vec::new();

        // Compositions
        for comp in &state.project.compositions {
            let badge = if comp.width >= 3840 {
                "4K".to_string()
            } else if comp.width >= 1920 {
                "1080p".to_string()
            } else {
                "COMP".to_string()
            };
            all_rows.push(ProjectItemRow {
                name: comp.name.clone(),
                type_name: "Composition".to_string(),
                type_color: ae::accent(),
                badge,
                size_bytes: 0,
                size_formatted: "—".to_string(),
                fps_display: if (comp.frame_rate - comp.frame_rate.round()).abs() < 1e-2 {
                    format!("{:.0}", comp.frame_rate)
                } else {
                    format!("{:.2}", comp.frame_rate)
                },
                icon: IconName::Film,
                icon_color: ae::accent(),
                selection: ProjectSelection::Composition(comp.id.clone()),
                path: None,
                dimensions: Some((comp.width, comp.height)),
                duration_str: Some(format!(
                    "{} · {} frames · Active Comp",
                    comp.duration.to_timecode_str(),
                    comp.duration.frames()
                )),
            });
        }

        // Media Assets
        for asset in &state.project.assets {
            let size_bytes = std::fs::metadata(&asset.path).map(|m| m.len()).unwrap_or(0);
            let size_formatted = format_file_size(size_bytes);
            let ext = asset
                .path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            let display_name = asset
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&asset.name)
                .to_string();

            let (type_name, type_color, badge, icon, icon_color, fps_display, dims, dur_str) =
                match &asset.asset_type {
                    project::AssetType::Video => {
                        let (type_str, badge) = match ext.as_str() {
                            "mov" => ("QuickTime", "ProRes 422"),
                            "mp4" => ("MPEG-4 Movie", "H.264"),
                            "webm" => ("WebM Video", "VP9"),
                            _ => ("QuickTime", "ProRes 422"),
                        };
                        (
                            type_str.to_string(),
                            ae::fog(),
                            badge.to_string(),
                            IconName::Film,
                            ae::fog(),
                            "25".to_string(),
                            Some((1920, 1080)),
                            Some("00:00:23:14 · 48.000 kHz / 16-bit / Stereo".to_string()),
                        )
                    }
                    project::AssetType::Image => {
                        let dims = image::image_dimensions(&asset.path).ok();
                        let (w, h) = dims.unwrap_or((1920, 1080));
                        let (type_str, badge, fps) = match ext.as_str() {
                            "exr" => ("OpenEXR Seq", "OpenEXR", "24.00"),
                            "png" => ("PNG Image", "PNG", "—"),
                            "jpg" | "jpeg" => ("JPEG Image", "JPEG", "—"),
                            "webp" => ("WebP Image", "WEBP", "—"),
                            _ => ("Image", "IMAGE", "—"),
                        };
                        (
                            type_str.to_string(),
                            ae::silver(),
                            badge.to_string(),
                            IconName::Image,
                            ae::silver(),
                            fps.to_string(),
                            Some((w, h)),
                            Some(format!("{w} × {h} · 32-bit RGBA · (1.00 PAR)")),
                        )
                    }
                    project::AssetType::Audio => {
                        let info = crate::audio::probe_audio(&asset.path);
                        let (type_str, badge) = match ext.as_str() {
                            "wav" => ("Wave Audio", "WAV"),
                            "mp3" => ("MP3 Audio", "MP3"),
                            "ogg" => ("Ogg Audio", "OGG"),
                            "flac" => ("FLAC Audio", "FLAC"),
                            "aac" => ("AAC Audio", "AAC"),
                            "m4a" => ("M4A Audio", "M4A"),
                            "aiff" => ("AIFF Audio", "AIFF"),
                            _ => ("Audio", "AUDIO"),
                        };
                        let rate = info
                            .map(|i| format!("{:.1}k", i.sample_rate as f64 / 1000.0))
                            .unwrap_or_else(|| "—".to_string());
                        let detail = info.map(|i| {
                            format!(
                                "{:.2}s · {:.3} kHz / {} ch",
                                i.duration,
                                i.sample_rate as f64 / 1000.0,
                                i.channels
                            )
                        });
                        (
                            type_str.to_string(),
                            ae::pearl(),
                            badge.to_string(),
                            IconName::Music,
                            ae::pearl(),
                            rate,
                            None,
                            detail,
                        )
                    }
                    project::AssetType::Vector => (
                        "Vector Graphic".to_string(),
                        ae::pearl(),
                        "SVG".to_string(),
                        IconName::Pen,
                        ae::pearl(),
                        "Vector".to_string(),
                        None,
                        Some("Scalable Vector Graphic · (1.00 PAR)".to_string()),
                    ),
                    _ => (
                        "Media File".to_string(),
                        ae::smoke(),
                        "FILE".to_string(),
                        IconName::Folder,
                        ae::smoke(),
                        "—".to_string(),
                        None,
                        None,
                    ),
                };

            all_rows.push(ProjectItemRow {
                name: display_name,
                type_name,
                type_color,
                badge,
                size_bytes,
                size_formatted,
                fps_display,
                icon,
                icon_color,
                selection: ProjectSelection::Asset(asset.id.clone()),
                path: Some(asset.path.clone()),
                dimensions: dims,
                duration_str: dur_str,
            });
        }

        // Solids and Adjustment Layers in active comp
        if let Some(comp) = comp_opt {
            for layer in &comp.layers {
                if let LayerSource::Solid {
                    width,
                    height,
                    color,
                    ..
                } = &layer.source
                {
                    all_rows.push(ProjectItemRow {
                        name: layer.name.clone(),
                        type_name: "Solid Footage".to_string(),
                        type_color: ae::pearl(),
                        badge: "SOLID".to_string(),
                        size_bytes: 0,
                        size_formatted: "—".to_string(),
                        fps_display: if (comp.frame_rate - comp.frame_rate.round()).abs() < 1e-2 {
                            format!("{:.0}", comp.frame_rate)
                        } else {
                            format!("{:.2}", comp.frame_rate)
                        },
                        icon: IconName::Square,
                        icon_color: Rgba {
                            r: color.value.r,
                            g: color.value.g,
                            b: color.value.b,
                            a: color.value.a,
                        },
                        selection: ProjectSelection::Solid(layer.id.clone()),
                        path: None,
                        dimensions: Some((*width, *height)),
                        duration_str: Some(format!("{} × {} · Solid Color", width, height)),
                    });
                } else if matches!(&layer.source, LayerSource::Procedural { .. }) {
                    all_rows.push(ProjectItemRow {
                        name: layer.name.clone(),
                        type_name: "Adjustment".to_string(),
                        type_color: ae::pearl(),
                        badge: "ADJUST".to_string(),
                        size_bytes: 0,
                        size_formatted: "—".to_string(),
                        fps_display: if (comp.frame_rate - comp.frame_rate.round()).abs() < 1e-2 {
                            format!("{:.0}", comp.frame_rate)
                        } else {
                            format!("{:.2}", comp.frame_rate)
                        },
                        icon: IconName::SlidersHorizontal,
                        icon_color: ae::pearl(),
                        selection: ProjectSelection::Adjustment(layer.id.clone()),
                        path: None,
                        dimensions: Some((comp.width, comp.height)),
                        duration_str: Some(format!(
                            "{} × {} · Adjustment Layer",
                            comp.width, comp.height
                        )),
                    });
                }
            }
        }

        let total_items = all_rows.len();
        let total_bytes: u64 = all_rows.iter().map(|r| r.size_bytes).sum();
        let total_size_formatted = if total_bytes > 0 {
            format_file_size(total_bytes)
        } else {
            "0 MB".to_string()
        };

        // 2. Filter and sort rows
        let query = self.search_query.trim().to_lowercase();
        let footage_ids: std::collections::HashSet<&str> = state
            .project
            .assets
            .iter()
            .filter(|a| {
                matches!(
                    a.asset_type,
                    project::AssetType::Image
                        | project::AssetType::Video
                        | project::AssetType::Audio
                        | project::AssetType::Vector
                )
            })
            .map(|a| a.id.as_str())
            .collect();
        let filter = self.filter;
        let mut rows: Vec<ProjectItemRow> = all_rows
            .into_iter()
            .filter(|r| {
                let type_ok = match filter {
                    ProjectFilterType::All => true,
                    ProjectFilterType::Compositions => {
                        matches!(r.selection, ProjectSelection::Composition(_))
                    }
                    ProjectFilterType::Footage => matches!(&r.selection, ProjectSelection::Asset(id) if footage_ids.contains(id.as_str())),
                    ProjectFilterType::Solids => matches!(r.selection, ProjectSelection::Solid(_)),
                    // No generator rows are built yet (procedural layers
                    // surface as Adjustment rows); the tab is wired for
                    // when they are.
                    ProjectFilterType::Generators => {
                        matches!(r.selection, ProjectSelection::Generator(_))
                    }
                };
                type_ok
                    && (query.is_empty()
                        || r.name.to_lowercase().contains(&query)
                        || r.type_name.to_lowercase().contains(&query))
            })
            .collect();

        match self.sort_mode {
            ProjectSortMode::Name => {
                rows.sort_by(|a, b| {
                    let cmp = a.name.to_lowercase().cmp(&b.name.to_lowercase());
                    if self.sort_ascending {
                        cmp
                    } else {
                        cmp.reverse()
                    }
                });
            }
            ProjectSortMode::Type => {
                rows.sort_by(|a, b| {
                    let cmp = a.type_name.cmp(&b.type_name).then(a.name.cmp(&b.name));
                    if self.sort_ascending {
                        cmp
                    } else {
                        cmp.reverse()
                    }
                });
            }
            ProjectSortMode::Size => {
                rows.sort_by(|a, b| {
                    let cmp = a.size_bytes.cmp(&b.size_bytes).then(a.name.cmp(&b.name));
                    if self.sort_ascending {
                        cmp
                    } else {
                        cmp.reverse()
                    }
                });
            }
            ProjectSortMode::FrameRate => {
                rows.sort_by(|a, b| {
                    let cmp = a.fps_display.cmp(&b.fps_display).then(a.name.cmp(&b.name));
                    if self.sort_ascending {
                        cmp
                    } else {
                        cmp.reverse()
                    }
                });
            }
        }

        // Selected item
        let selected_row: Option<&ProjectItemRow> = if let Some(ref sel) = self.selected_item {
            rows.iter()
                .find(|r| &r.selection == sel)
                .or_else(|| rows.first())
        } else {
            rows.first()
        };

        // 3. Top Panel Header: [::] [📁 Project •]    [🗗] [⋮]
        let p_more_menu = cx.entity().clone();
        let panel_header = h_flex()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(ae::border())
            .bg(ae::graphite())
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(icon_box_color(IconName::GripVertical, ae::dimmed()))
                    .child(icon_box_color(IconName::Folder, ae::white()))
                    .child(
                        div()
                            .font_bold()
                            .text_sm()
                            .text_color(ae::white())
                            .child("Project"),
                    )
                    .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(ae::text())),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(
                        div()
                            .cursor_pointer()
                            .p_1()
                            .rounded_sm()
                            .text_color(ae::steel())
                            .hover(|s| s.bg(ae::line2()).text_color(ae::white()))
                            .child(icon_box(IconName::Copy)),
                    )
                    .child(
                        div()
                            .cursor_pointer()
                            .p_1()
                            .rounded_sm()
                            .text_color(ae::steel())
                            .hover(|s| s.bg(ae::line2()).text_color(ae::white()))
                            .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                                let pos = event.position;
                                p_more_menu.update(cx, |this, cx| {
                                    this.open_context_menu(
                                        ProjectContextMenuTarget::BinBackground,
                                        pos,
                                    );
                                    cx.notify();
                                });
                            })
                            .child(icon_box(IconName::EllipsisVertical)),
                    ),
            );

        // Filter tabs (ProjectFilterType): pills above the preview card.
        let p_filter = cx.entity().clone();
        let mut filter_row = h_flex().gap_1().px_3().pb_2().items_center();
        for (label, value) in [
            ("All", ProjectFilterType::All),
            ("Compositions", ProjectFilterType::Compositions),
            ("Footage", ProjectFilterType::Footage),
            ("Solids", ProjectFilterType::Solids),
            ("Generators", ProjectFilterType::Generators),
        ] {
            let active = self.filter == value;
            let p = p_filter.clone();
            filter_row = filter_row.child(
                div()
                    .id(SharedString::from(format!("project_filter_{label}")))
                    .test_support()
                    .cursor_pointer()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .text_xs()
                    .bg(if active { ae::accent() } else { ae::control() })
                    .text_color(if active { ae::on_accent() } else { ae::white() })
                    .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                        p.update(cx, |this, cx| {
                            this.filter = value;
                            cx.notify();
                        });
                    })
                    .child(label),
            );
        }

        // 4. Selected Item Info Card
        let preview_card = if let Some(item) = selected_row {
            let dims_line = if let Some((w, h)) = item.dimensions {
                let fps = if item.fps_display == "—" {
                    "25.00 fps".to_string()
                } else {
                    format!("{} fps", item.fps_display)
                };
                format!("{w} × {h}  ·  (1.00 PAR)  ·  {fps}")
            } else {
                format!("(1.00 PAR)  ·  {} fps", item.fps_display)
            };
            let dur_line = item
                .duration_str
                .clone()
                .unwrap_or_else(|| "00:00:23:14 · 48.000 kHz / 16-bit / Stereo".to_string());
            let thumb_badge = if item.dimensions.map(|(w, _)| w >= 3840).unwrap_or(false) {
                "4K"
            } else if item.dimensions.map(|(w, _)| w >= 1280).unwrap_or(false) {
                "HD"
            } else if item.type_name.contains("Audio") {
                "AUDIO"
            } else if item.type_name.contains("Vector") {
                "VEC"
            } else {
                "HD"
            };

            h_flex()
                .mx_2p5()
                .my_2()
                .p_2p5()
                .rounded_lg()
                .bg(ae::iron())
                .border_1()
                .border_color(ae::border())
                .items_center()
                .justify_between()
                .gap_2p5()
                .child(
                    h_flex()
                        .gap_2p5()
                        .items_center()
                        .flex_1()
                        .overflow_hidden()
                        .child(
                            div()
                                .w(px(58.))
                                .h(px(52.))
                                .rounded_md()
                                .bg(ae::graphite())
                                .border_1()
                                .border_color(ae::border())
                                .relative()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child({
                                    if let (Some(p), IconName::Image) = (&item.path, item.icon) {
                                        gpui::img(p.clone())
                                            .size_full()
                                            .rounded_md()
                                            .into_any_element()
                                    } else {
                                        icon_box_size(item.icon, 22.)
                                            .text_color(item.icon_color)
                                            .into_any_element()
                                    }
                                })
                                .child(
                                    div()
                                        .absolute()
                                        .bottom(px(2.))
                                        .right(px(3.))
                                        .text_xs()
                                        .font_bold()
                                        .text_color(ae::steel())
                                        .child(thumb_badge),
                                ),
                        )
                        .child(
                            v_flex()
                                .gap_0p5()
                                .flex_1()
                                .overflow_hidden()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .font_bold()
                                                .text_sm()
                                                .text_color(ae::white())
                                                .truncate()
                                                .child(item.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .text_xs()
                                                .font_semibold()
                                                .bg(ae::glass_soft())
                                                .border_1()
                                                .border_color(ae::glass_border())
                                                .text_color(ae::white())
                                                .child(item.badge.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(ae::steel())
                                        .truncate()
                                        .child(dims_line),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(ae::dimmed())
                                        .truncate()
                                        .child(dur_line),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(ae::steel())
                        .child(item.size_formatted.clone()),
                )
                .into_any_element()
        } else {
            h_flex()
                .mx_2p5()
                .my_2()
                .p_2p5()
                .rounded_lg()
                .bg(ae::iron())
                .border_1()
                .border_color(ae::border())
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .text_color(ae::steel())
                        .child("No media selected · Import media to start"),
                )
                .into_any_element()
        };

        // 5. Search Bar & View Mode Toggle
        let p_search_clear = cx.entity().clone();
        let p_view_list = cx.entity().clone();
        let p_view_grid = cx.entity().clone();
        let is_grid = self.view_mode == ProjectViewMode::Grid;

        let search_bar = h_flex()
            .px_2p5()
            .pb_2()
            .gap_2()
            .items_center()
            .child(
                h_flex()
                    .flex_1()
                    .h(px(28.))
                    .px_2()
                    .rounded_md()
                    .bg(ae::iron())
                    .border_1()
                    .border_color(ae::border())
                    .items_center()
                    .gap_1p5()
                    .child(icon_box_color(IconName::Search, ae::dimmed()))
                    .child(
                        Input::new(&search_input.read(cx).0)
                            .id("project_search_input")
                            .w_full(),
                    )
                    .child(if !query.is_empty() {
                        let s_inp = search_input.read(cx).0.clone();
                        div()
                            .cursor_pointer()
                            .p_0p5()
                            .text_color(ae::steel())
                            .hover(|s| s.text_color(ae::white()))
                            .on_mouse_down(MouseButton::Left, move |_e, window, cx| {
                                s_inp.update(cx, |inp, cx| inp.set_value("", window, cx));
                                p_search_clear.update(cx, |this, cx| {
                                    this.search_query.clear();
                                    cx.notify();
                                });
                            })
                            .child(icon_box(IconName::X))
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    }),
            )
            .child(
                h_flex()
                    .h(px(28.))
                    .rounded_md()
                    .bg(ae::iron())
                    .border_1()
                    .border_color(ae::border())
                    .p_0p5()
                    .gap_0p5()
                    .child(
                        div()
                            .id("project_view_list")
                            .test_support()
                            .cursor_pointer()
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(if !is_grid {
                                ae::line2()
                            } else {
                                ae::transparent()
                            })
                            .text_color(if !is_grid { ae::white() } else { ae::steel() })
                            .hover(|s| s.text_color(ae::white()))
                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                p_view_list.update(cx, |this, cx| {
                                    this.view_mode = ProjectViewMode::List;
                                    cx.notify();
                                });
                            })
                            .child(icon_box(IconName::List)),
                    )
                    .child(
                        div()
                            .id("project_view_grid")
                            .test_support()
                            .cursor_pointer()
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(if is_grid {
                                ae::line2()
                            } else {
                                ae::transparent()
                            })
                            .text_color(if is_grid { ae::white() } else { ae::steel() })
                            .hover(|s| s.text_color(ae::white()))
                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                p_view_grid.update(cx, |this, cx| {
                                    this.view_mode = ProjectViewMode::Grid;
                                    cx.notify();
                                });
                            })
                            .child(icon_box(IconName::LayoutGrid)),
                    ),
            );

        // 6. Table Header: Name ▲ | 🏷 Type | Size | Frame Ra..
        let p_sort_name = cx.entity().clone();
        let p_sort_type = cx.entity().clone();
        let p_sort_size = cx.entity().clone();
        let p_sort_fps = cx.entity().clone();

        let name_arrow = if self.sort_mode == ProjectSortMode::Name {
            if self.sort_ascending {
                "▲"
            } else {
                "▼"
            }
        } else {
            ""
        };
        let type_arrow = if self.sort_mode == ProjectSortMode::Type {
            if self.sort_ascending {
                "▲"
            } else {
                "▼"
            }
        } else {
            ""
        };
        let size_arrow = if self.sort_mode == ProjectSortMode::Size {
            if self.sort_ascending {
                "▲"
            } else {
                "▼"
            }
        } else {
            ""
        };
        let fps_arrow = if self.sort_mode == ProjectSortMode::FrameRate {
            if self.sort_ascending {
                "▲"
            } else {
                "▼"
            }
        } else {
            ""
        };

        let table_header = h_flex()
            .h(px(24.))
            .px_2p5()
            .bg(ae::graphite())
            .border_y_1()
            .border_color(ae::border())
            .text_xs()
            .font_medium()
            .text_color(ae::steel())
            .items_center()
            .child(
                h_flex()
                    .id("project_sort_name")
                    .test_support()
                    .flex_1()
                    .gap_1()
                    .cursor_pointer()
                    .items_center()
                    .hover(|s| s.text_color(ae::white()))
                    .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                        p_sort_name.update(cx, |this, cx| {
                            if this.sort_mode == ProjectSortMode::Name {
                                this.sort_ascending = !this.sort_ascending;
                            } else {
                                this.sort_mode = ProjectSortMode::Name;
                                this.sort_ascending = true;
                            }
                            cx.notify();
                        });
                    })
                    .child(format!("Name {name_arrow}")),
            )
            .child(div().w(px(1.)).h(px(12.)).bg(ae::border()).mx_1())
            .child(
                h_flex()
                    .id("project_sort_type")
                    .test_support()
                    .w(px(110.))
                    .gap_1()
                    .cursor_pointer()
                    .items_center()
                    .hover(|s| s.text_color(ae::white()))
                    .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                        p_sort_type.update(cx, |this, cx| {
                            if this.sort_mode == ProjectSortMode::Type {
                                this.sort_ascending = !this.sort_ascending;
                            } else {
                                this.sort_mode = ProjectSortMode::Type;
                                this.sort_ascending = true;
                            }
                            cx.notify();
                        });
                    })
                    .child(icon_box_color(IconName::Tag, ae::dimmed()))
                    .child(format!("Type {type_arrow}")),
            )
            .child(div().w(px(1.)).h(px(12.)).bg(ae::border()).mx_1())
            .child(
                div()
                    .id("project_sort_size")
                    .test_support()
                    .w(px(65.))
                    .text_right()
                    .cursor_pointer()
                    .hover(|s| s.text_color(ae::white()))
                    .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                        p_sort_size.update(cx, |this, cx| {
                            if this.sort_mode == ProjectSortMode::Size {
                                this.sort_ascending = !this.sort_ascending;
                            } else {
                                this.sort_mode = ProjectSortMode::Size;
                                this.sort_ascending = true;
                            }
                            cx.notify();
                        });
                    })
                    .child(format!("Size {size_arrow}")),
            )
            .child(div().w(px(1.)).h(px(12.)).bg(ae::border()).mx_1())
            .child(
                div()
                    .id("project_sort_framerate")
                    .test_support()
                    .w(px(70.))
                    .text_right()
                    .cursor_pointer()
                    .hover(|s| s.text_color(ae::white()))
                    .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                        p_sort_fps.update(cx, |this, cx| {
                            if this.sort_mode == ProjectSortMode::FrameRate {
                                this.sort_ascending = !this.sort_ascending;
                            } else {
                                this.sort_mode = ProjectSortMode::FrameRate;
                                this.sort_ascending = true;
                            }
                            cx.notify();
                        });
                    })
                    .child(format!("Frame Ra.. {fps_arrow}")),
            );

        // 7. Table rows in list mode
        let mut row_elements: Vec<AnyElement> = Vec::new();
        for row in &rows {
            let row_id = match &row.selection {
                ProjectSelection::Composition(cid) => format!("project_comp_item_{cid}"),
                ProjectSelection::Asset(aid) => format!("project_asset_item_{aid}"),
                ProjectSelection::Solid(sid) => format!("project_solid_item_{sid}"),
                ProjectSelection::Adjustment(lid) => format!("project_adjustment_item_{lid}"),
                ProjectSelection::Generator(gid) => format!("project_generator_item_{gid}"),
            };
            let is_selected = self.selected_item.as_ref() == Some(&row.selection);
            let p_select = cx.entity().clone();
            let sel_for_click = row.selection.clone();
            let s_double = self.state.clone();
            let sel_for_double = row.selection.clone();
            let p_rclick = cx.entity().clone();
            let rclick_target = match &row.selection {
                ProjectSelection::Composition(cid) => {
                    ProjectContextMenuTarget::Composition(cid.clone())
                }
                ProjectSelection::Asset(aid) => ProjectContextMenuTarget::Asset(aid.clone()),
                ProjectSelection::Solid(sid) => ProjectContextMenuTarget::Solid(sid.clone()),
                ProjectSelection::Adjustment(lid) | ProjectSelection::Generator(lid) => {
                    ProjectContextMenuTarget::Generator(lid.clone())
                }
            };

            let el = h_flex()
                .id(SharedString::from(row_id))
                .test_support()
                .h(px(28.))
                .px_2p5()
                .rounded_sm()
                .cursor_pointer()
                .items_center()
                .bg(if is_selected {
                    ae::pewter()
                } else {
                    ae::transparent()
                })
                .hover(|s| if is_selected { s } else { s.bg(ae::c1a1a1e()) })
                .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                    p_select.update(cx, |this, cx| {
                        this.selected_item = Some(sel_for_click.clone());
                        cx.notify();
                    });
                    if event.click_count >= 2 {
                        match &sel_for_double {
                            ProjectSelection::Composition(cid) => {
                                s_double.update(cx, |s, cx| {
                                    s.set_active_composition(cid);
                                    cx.notify();
                                });
                            }
                            ProjectSelection::Asset(aid) => {
                                s_double.update(cx, |s, cx| {
                                    let _ = s.add_asset_layer(aid);
                                    cx.notify();
                                });
                            }
                            _ => {}
                        }
                    }
                })
                .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                    let pos = event.position;
                    p_rclick.update(cx, |this, cx| {
                        this.open_context_menu(rclick_target.clone(), pos);
                        cx.notify();
                    });
                })
                .child(
                    h_flex()
                        .flex_1()
                        .gap_2()
                        .items_center()
                        .overflow_hidden()
                        .child(icon_box_color(row.icon, row.icon_color))
                        .child(
                            div()
                                .truncate()
                                .font_medium()
                                .text_xs()
                                .text_color(if is_selected {
                                    ae::white()
                                } else {
                                    ae::paper()
                                })
                                .child(row.name.clone()),
                        ),
                )
                .child(
                    h_flex()
                        .w(px(110.))
                        .gap_1p5()
                        .items_center()
                        .overflow_hidden()
                        .child(div().w(px(7.)).h(px(7.)).rounded_xs().bg(row.type_color))
                        .child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(ae::smoke())
                                .child(row.type_name.clone()),
                        ),
                )
                .child(
                    div()
                        .w(px(65.))
                        .text_right()
                        .text_xs()
                        .text_color(if is_selected {
                            ae::white()
                        } else {
                            ae::smoke()
                        })
                        .child(row.size_formatted.clone()),
                )
                .child(
                    div()
                        .w(px(70.))
                        .text_right()
                        .text_xs()
                        .text_color(ae::smoke())
                        .child(row.fps_display.clone()),
                );

            row_elements.push(el.into_any_element());
        }

        // 8. Drag media anywhere to import zone
        let p_drop_import = import_state.clone();
        let drop_zone = div()
            .id("import_media_button")
            .test_support()
            .w_full()
            .py_6()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                let s_imp = p_drop_import.clone();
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
                                        "Media Files",
                                        &[
                                            "png", "jpg", "jpeg", "mp4", "mov", "webm", "svg",
                                            "wav", "mp3", "exr",
                                        ],
                                    )
                                    .pick_file();
                                let _ = tx.send(file);
                            });
                        if let Ok(Some(path)) = rx.recv() {
                            cx.update(|cx| {
                                s_imp.update(cx, |s, cx| {
                                    let _ = s.import_media_file(path);
                                    cx.notify();
                                });
                            });
                        }
                    }
                })
                .detach();
            })
            .child(
                div()
                    .text_xs()
                    .text_color(ae::c63636b())
                    .hover(|s| s.text_color(ae::smoke()))
                    .child("+ Drag media anywhere to import"),
            );

        // 9. Bottom status & action toolbar
        let p_bottom_folder = import_state.clone();
        let p_bottom_comp = cx.entity().clone();
        let p_bottom_solid = add_state.clone();
        let p_bottom_info = cx.entity().clone();
        let p_bottom_del = del_state.clone();
        let current_sel = self.selected_item.clone();

        let bottom_bar = h_flex()
            .h(px(32.))
            .px_3()
            .bg(ae::graphite())
            .border_t_1()
            .border_color(ae::border())
            .items_center()
            .justify_between()
            .child(
                div()
                    .font_bold()
                    .text_xs()
                    .text_color(ae::text())
                    .child(format!("{total_items} items  ·  {total_size_formatted}")),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(
                        div()
                            .id("new_folder_button")
                            .test_support()
                            .cursor_pointer()
                            .p_1()
                            .rounded_sm()
                            .text_color(ae::steel())
                            .hover(|s| s.bg(ae::line2()).text_color(ae::white()))
                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                let s_imp = p_bottom_folder.clone();
                                cx.spawn(|cx: &mut AsyncApp| {
                                    let cx = cx.clone();
                                    async move {
                                        let (tx, rx) = std::sync::mpsc::channel();
                                        let _ = std::thread::Builder::new()
                                            .name("folder-dialog-worker".to_string())
                                            .stack_size(8 * 1024 * 1024)
                                            .spawn(move || {
                                                let dir = rfd::FileDialog::new().pick_folder();
                                                let _ = tx.send(dir);
                                            });
                                        if let Ok(Some(dir)) = rx.recv() {
                                            if let Ok(entries) = std::fs::read_dir(&dir) {
                                                for entry in entries.flatten() {
                                                    let p = entry.path();
                                                    if p.is_file() {
                                                        let ext = p
                                                            .extension()
                                                            .and_then(|s| s.to_str())
                                                            .unwrap_or("")
                                                            .to_lowercase();
                                                        if [
                                                            "png", "jpg", "jpeg", "mp4", "mov",
                                                            "webm", "svg", "wav", "mp3", "exr",
                                                        ]
                                                        .contains(&ext.as_str())
                                                        {
                                                            let p_clone = p.clone();
                                                            cx.update(|cx| {
                                                                s_imp.update(cx, |s, cx| {
                                                                    let _ = s
                                                                        .import_media_file(p_clone);
                                                                    cx.notify();
                                                                });
                                                            });
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                })
                                .detach();
                            })
                            .child(icon_box(IconName::FolderPlus)),
                    )
                    .child(
                        div()
                            .id("new_comp_button")
                            .test_support()
                            .cursor_pointer()
                            .p_1()
                            .rounded_sm()
                            .text_color(ae::steel())
                            .hover(|s| s.bg(ae::line2()).text_color(ae::white()))
                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                p_bottom_comp.update(cx, |this, cx| {
                                    this.show_new_comp = true;
                                    let num = this.state.read(cx).project.compositions.len() + 1;
                                    this.nc_name = format!("Comp {num}");
                                    cx.notify();
                                });
                            })
                            .child(icon_box(IconName::Film)),
                    )
                    .child(
                        div()
                            .id("add_solid_button")
                            .test_support()
                            .cursor_pointer()
                            .p_1()
                            .rounded_sm()
                            .text_color(ae::steel())
                            .hover(|s| s.bg(ae::line2()).text_color(ae::white()))
                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                p_bottom_solid.update(cx, |s, cx| {
                                    let color = Color::from_rgba_u8(245, 158, 11, 255);
                                    let _ = s.add_solid_layer("New Solid", color, 0, 0);
                                    cx.notify();
                                });
                            })
                            .child(icon_box(IconName::Plus)),
                    )
                    .child(
                        div()
                            .id("project_info_button")
                            .test_support()
                            .cursor_pointer()
                            .p_1()
                            .rounded_sm()
                            .text_color(ae::steel())
                            .hover(|s| s.bg(ae::line2()).text_color(ae::white()))
                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                p_bottom_info.update(cx, |this, cx| {
                                    this.show_interpret_dialog = !this.show_interpret_dialog;
                                    cx.notify();
                                });
                            })
                            .child(icon_box(IconName::Info)),
                    )
                    .child(
                        div()
                            .id("delete_asset_button")
                            .test_support()
                            .cursor_pointer()
                            .p_1()
                            .rounded_sm()
                            .text_color(ae::steel())
                            .hover(|s| s.bg(ae::danger()).text_color(ae::on_accent()))
                            .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                                let sel = current_sel.clone();
                                p_bottom_del.update(cx, |s, cx| {
                                    match sel {
                                        Some(ProjectSelection::Asset(aid)) => {
                                            let _ = s.delete_asset(&aid);
                                        }
                                        Some(ProjectSelection::Solid(lid))
                                        | Some(ProjectSelection::Adjustment(lid))
                                        | Some(ProjectSelection::Generator(lid)) => {
                                            let _ = s.remove_layer_by_id(&lid);
                                        }
                                        _ => {
                                            let _ = s.delete_selected_layer();
                                        }
                                    }
                                    cx.notify();
                                });
                            })
                            .child(icon_box(IconName::Trash)),
                    ),
            );

        // 10. Root container assembly
        let p_bin_rclick = cx.entity().clone();
        let mut root = div()
            .id("project_panel")
            .test_support()
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .overflow_hidden()
            .bg(ae::c0e0e11())
            .text_color(cx.theme().foreground)
            .child(panel_header)
            .child(filter_row)
            .child(preview_card)
            .child(search_bar);

        if !is_grid {
            root = root.child(table_header).child(
                v_flex()
                    .id("project_assets")
                    .test_support()
                    .flex_1()
                    .overflow_y_scroll()
                    .px_1()
                    .py_1()
                    .gap_0p5()
                    .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                        let pos = event.position;
                        p_bin_rclick.update(cx, |this, cx| {
                            this.open_context_menu(ProjectContextMenuTarget::BinBackground, pos);
                            cx.notify();
                        });
                    })
                    .children(row_elements)
                    .child(drop_zone),
            );
        } else {
            let mut grid_cards: Vec<AnyElement> = Vec::new();
            for row in &rows {
                grid_cards.push(project_grid_card(
                    row,
                    &self.selected_item,
                    &cx.entity().clone(),
                    cx,
                ));
            }
            root = root.child(
                v_flex()
                    .id("project_assets")
                    .test_support()
                    .flex_1()
                    .overflow_y_scroll()
                    .px_2()
                    .py_2()
                    .on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                        let pos = event.position;
                        p_bin_rclick.update(cx, |this, cx| {
                            this.open_context_menu(ProjectContextMenuTarget::BinBackground, pos);
                            cx.notify();
                        });
                    })
                    .child(project_grid_wrap(grid_cards))
                    .child(drop_zone),
            );
        }

        root = root.child(bottom_bar);

        if let Some(ref target) = self.context_menu {
            let p_close = cx.entity().clone();
            let s_menu = self.state.clone();
            let mut menu_items = v_flex().gap_0p5().p_1();

            match target {
                ProjectContextMenuTarget::BinBackground => {
                    let p_comp = p_close.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("proj_ctx_new_composition")
                            .test_support()
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .font_semibold()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                p_comp.update(cx, |this, cx| {
                                    this.show_new_comp = true;
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("New Composition..."),
                    );
                    let s_new = s_menu.clone();
                    let p_new = p_close.clone();
                    menu_items = menu_items
                        .child(
                            div()
                                .id("proj_ctx_new_solid")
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
                                    s_new.update(cx, |s, cx| {
                                        let _ = s.add_solid_layer(
                                            "New Solid",
                                            Color::from_rgba_u8(245, 158, 11, 255),
                                            0,
                                            0,
                                        );
                                        cx.notify();
                                    });
                                    p_new.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("New Solid Layer"),
                        )
                        .child({
                            let s_txt = s_menu.clone();
                            let p_txt = p_close.clone();
                            div()
                                .id("proj_ctx_new_text")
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
                                .child("New Text Layer")
                        })
                        .child({
                            let s_adj = s_menu.clone();
                            let p_adj = p_close.clone();
                            div()
                                .id("proj_ctx_new_adjustment")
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
                                .child("New Adjustment Layer")
                        })
                        .child({
                            let s_smp = s_menu.clone();
                            let p_smp = p_close.clone();
                            div()
                                .id("proj_ctx_import_sample")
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
                                    s_smp.update(cx, |s, cx| {
                                        let _ = s.import_sample_image();
                                        cx.notify();
                                    });
                                    p_smp.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Import Sample Footage")
                        })
                        .child({
                            let bnull_s = s_menu.clone();
                            let bnull_p = p_close.clone();
                            div()
                                .id("proj_ctx_new_null")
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
                                    bnull_s.update(cx, |s, cx| {
                                        let _ = s.add_null_layer(None);
                                        cx.notify();
                                    });
                                    bnull_p.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("New Null Layer")
                        })
                        .child({
                            let bsmpv_s = s_menu.clone();
                            let bsmpv_p = p_close.clone();
                            div()
                                .id("proj_ctx_import_sample_video")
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
                                    bsmpv_s.update(cx, |s, cx| {
                                        let _ = s.import_sample_video();
                                        cx.notify();
                                    });
                                    bsmpv_p.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Import Sample Video")
                        })
                        .child({
                            let has_bg_asset = s_menu.read(cx).asset_clipboard.is_some();
                            let s_pst = s_menu.clone();
                            let p_pst = p_close.clone();
                            let mut pst_item = div()
                                .id("proj_ctx_paste_asset_bg")
                                .test_support()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs();
                            if has_bg_asset {
                                pst_item = pst_item
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(cx.theme().accent)
                                            .text_color(cx.theme().accent_foreground)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        move |_event, _window, cx| {
                                            s_pst.update(cx, |s, cx| {
                                                let _ = s.paste_copied_asset();
                                                cx.notify();
                                            });
                                            p_pst.update(cx, |this, cx| {
                                                this.close_context_menu();
                                                cx.notify();
                                            });
                                        },
                                    );
                            } else {
                                pst_item = pst_item
                                    .text_color(cx.theme().muted_foreground)
                                    .cursor_not_allowed();
                            }
                            pst_item.child("Paste Asset")
                        });
                }
                ProjectContextMenuTarget::Asset(asset_id) => {
                    let aid = asset_id.clone();
                    let s_add = s_menu.clone();
                    let p_add = p_close.clone();
                    let aid2 = asset_id.clone();
                    let s_del = s_menu.clone();
                    let p_del = p_close.clone();
                    let aid3 = asset_id.clone();
                    let s_kf = s_menu.clone();
                    let p_kf = p_close.clone();
                    let aid_cpy = asset_id.clone();
                    let s_cpy = s_menu.clone();
                    let p_cpy = p_close.clone();
                    let has_asset = s_menu.read(cx).asset_clipboard.is_some();
                    let s_pst = s_menu.clone();
                    let p_pst = p_close.clone();
                    let mut pst_item = div()
                        .id("proj_ctx_paste_asset")
                        .test_support()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .text_xs();
                    if has_asset {
                        pst_item = pst_item
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(cx.theme().accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                s_pst.update(cx, |s, cx| {
                                    let _ = s.paste_copied_asset();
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
                    let asset_path_rev = s_menu
                        .read(cx)
                        .project
                        .get_asset(asset_id)
                        .map(|a| a.path.clone());
                    if let Some(path_rev) = asset_path_rev {
                        let p_rev = p_close.clone();
                        menu_items = menu_items.child(
                            div()
                                .id("proj_ctx_reveal_asset")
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
                                    let path_spawn = path_rev.clone();
                                    std::thread::spawn(move || {
                                        #[cfg(windows)]
                                        let _ = std::process::Command::new("explorer")
                                            .arg(&path_spawn)
                                            .spawn();
                                        #[cfg(target_os = "macos")]
                                        let _ = std::process::Command::new("open")
                                            .arg(&path_spawn)
                                            .spawn();
                                        #[cfg(all(not(windows), not(target_os = "macos")))]
                                        let _ = std::process::Command::new("xdg-open")
                                            .arg(&path_spawn)
                                            .spawn();
                                    });
                                    p_rev.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Reveal in Explorer"),
                        );
                    }

                    menu_items = menu_items
                        .child(
                            div()
                                .id("proj_ctx_add_asset")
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
                                    s_add.update(cx, |s, cx| {
                                        let _ = s.add_asset_layer(&aid);
                                        cx.notify();
                                    });
                                    p_add.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Add to Composition"),
                        )
                        .child(
                            div()
                                .id("proj_ctx_copy_asset")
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
                                        let _ = s.copy_asset(&aid_cpy);
                                        cx.notify();
                                    });
                                    p_cpy.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Copy Asset"),
                        )
                        .child(pst_item.child("Paste Asset"))
                        .child(
                            div()
                                .id("proj_ctx_del_asset")
                                .test_support()
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs()
                                .hover(|s| s.bg(ae::danger()).text_color(ae::on_accent()))
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_del.update(cx, |s, cx| {
                                        let _ = s.delete_asset(&aid2);
                                        cx.notify();
                                    });
                                    p_del.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Delete Asset"),
                        )
                        .child(
                            div()
                                .id("proj_ctx_del_keyframes_asset")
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
                                    s_kf.update(cx, |s, cx| {
                                        s.delete_all_keyframes_for_asset(&aid3);
                                        cx.notify();
                                    });
                                    p_kf.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Delete All Keyframes"),
                        );
                }
                ProjectContextMenuTarget::Solid(solid_id) => {
                    let sid = solid_id.clone();
                    let s_del = s_menu.clone();
                    let p_del = p_close.clone();
                    let sid_add = solid_id.clone();
                    let s_add = s_menu.clone();
                    let p_add = p_close.clone();
                    let sid_kf = solid_id.clone();
                    let s_kf = s_menu.clone();
                    let p_kf = p_close.clone();
                    menu_items = menu_items
                        .child(
                            div()
                                .id("proj_ctx_add_solid")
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
                                    s_add.update(cx, |s, cx| {
                                        let _ = s.duplicate_layer(&sid_add);
                                        cx.notify();
                                    });
                                    p_add.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Add to Composition"),
                        )
                        .child(
                            div()
                                .id("proj_ctx_del_solid")
                                .test_support()
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs()
                                .hover(|s| s.bg(ae::danger()).text_color(ae::on_accent()))
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_del.update(cx, |s, cx| {
                                        let _ = s.remove_layer_by_id(&sid);
                                        cx.notify();
                                    });
                                    p_del.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Delete Solid"),
                        )
                        .child(
                            div()
                                .id("proj_ctx_del_keyframes_solid")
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
                                    s_kf.update(cx, |s, cx| {
                                        s.delete_all_keyframes_on_layer(&sid_kf);
                                        cx.notify();
                                    });
                                    p_kf.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Delete All Keyframes"),
                        );
                }
                ProjectContextMenuTarget::Generator(gen_id) => {
                    let gid = gen_id.clone();
                    let s_del = s_menu.clone();
                    let p_del = p_close.clone();
                    let gid_dup = gen_id.clone();
                    let s_dup = s_menu.clone();
                    let p_dup = p_close.clone();
                    menu_items = menu_items
                        .child(
                            div()
                                .id("proj_ctx_dup_generator")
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
                                    s_dup.update(cx, |s, cx| {
                                        let _ = s.duplicate_layer(&gid_dup);
                                        cx.notify();
                                    });
                                    p_dup.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Duplicate Generator"),
                        )
                        .child(
                            div()
                                .id("proj_ctx_del_generator")
                                .test_support()
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs()
                                .hover(|s| s.bg(ae::danger()).text_color(ae::on_accent()))
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_del.update(cx, |s, cx| {
                                        let _ = s.remove_layer_by_id(&gid);
                                        cx.notify();
                                    });
                                    p_del.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Delete Generator"),
                        );
                }
                ProjectContextMenuTarget::Composition(comp_id) => {
                    let cid = comp_id.clone();
                    let s_open = s_menu.clone();
                    let p_open = p_close.clone();
                    let cid_open = comp_id.clone();
                    let s_del = s_menu.clone();
                    let p_del = p_close.clone();
                    let s_dup = s_menu.clone();
                    let p_dup = p_close.clone();
                    let cid_dup = comp_id.clone();
                    menu_items = menu_items.child(
                        div()
                            .id("proj_ctx_dup_comp")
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
                                s_dup.update(cx, |s, cx| {
                                    let _ = s.duplicate_composition(&cid_dup);
                                    cx.notify();
                                });
                                p_dup.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .child("Duplicate Composition"),
                    );

                    menu_items = menu_items
                        .child(
                            div()
                                .id("proj_ctx_open_comp")
                                .test_support()
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs()
                                .font_semibold()
                                .hover(|s| {
                                    s.bg(cx.theme().accent)
                                        .text_color(cx.theme().accent_foreground)
                                })
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_open.update(cx, |s, cx| {
                                        s.set_active_composition(&cid_open);
                                        cx.notify();
                                    });
                                    p_open.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Open Composition"),
                        )
                        .child(
                            div()
                                .id("proj_ctx_del_comp")
                                .test_support()
                                .cursor_pointer()
                                .px_2()
                                .py_1()
                                .rounded_sm()
                                .text_xs()
                                .hover(|s| s.bg(ae::danger()).text_color(ae::on_accent()))
                                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                    s_del.update(cx, |s, cx| {
                                        let _ = s.delete_composition(&cid);
                                        cx.notify();
                                    });
                                    p_del.update(cx, |this, cx| {
                                        this.close_context_menu();
                                        cx.notify();
                                    });
                                })
                                .child("Delete Composition"),
                        );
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
            let p_dismiss_bg = cx.entity().clone();
            let p_dismiss_r = cx.entity().clone();
            let backdrop = deferred(
                Positioner::corner(Anchor::TopLeft, point(px(0.), px(0.)))
                    .margin(px(0.))
                    .child(
                        div()
                            .id("project_context_menu_backdrop")
                            .test_support()
                            .size_full()
                            .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                                p_dismiss_bg.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            })
                            .on_mouse_down(MouseButton::Right, move |_event, _window, cx| {
                                p_dismiss_r.update(cx, |this, cx| {
                                    this.close_context_menu();
                                    cx.notify();
                                });
                            }),
                    ),
            );
            root = root.child(backdrop);

            // Cursor-anchored: opens exactly under the mouse (viewport
            // clamped), not at a fixed corner.
            let menu_pos = self.menu_pos.unwrap_or(point(px(20.), px(40.)));
            let p_menu_out = cx.entity().clone();
            let menu_box = div()
                .id("project_context_menu")
                .test_support()
                .w(px(200.))
                .max_h(px((window.bounds().size.height / px(1.0) - 16.0).max(120.0)))
                .overflow_y_scroll()
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .rounded_md()
                .shadow_lg()
                .on_mouse_down_out(move |_event, _window, cx| {
                    p_menu_out.update(cx, |this, cx| {
                        this.close_context_menu();
                        cx.notify();
                    });
                })
                .child(menu_items);
            let overlay = deferred(
                Positioner::corner(Anchor::TopLeft, menu_pos)
                    .margin(px(8.))
                    .occlude()
                    .child(menu_box),
            );

            root = root.child(overlay);
        }

        if self.show_new_comp {
            let panel_self = cx.entity().clone();
            root = root.child(self.render_new_comp_dialog(&panel_self, window, cx));
        }

        if self.show_interpret_dialog {
            let panel_self = cx.entity().clone();
            root = root.child(self.render_interpret_dialog(&panel_self, window, cx));
        }

        root
    }
}

impl BasePanel for ProjectPanel {
    fn panel_name(&self) -> &'static str {
        "project"
    }
}

impl Panel for ProjectPanel {
    fn tab_name(&self, _cx: &App) -> Option<SharedString> {
        Some("Project".into())
    }

    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        "Project"
    }
}
