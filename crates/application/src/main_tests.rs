// Application UI tests (extracted from main.rs; declared there via
// #[path] so super::* still refers to the crate root).

use super::AppView;
use crate::state::EditorState;
use gpui_kit::component::dock::{DockPlacement, PanelId};
use gpui_kit::component::{ActiveTheme, Root, Theme, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{px, size, Action as _, AppContext as _, Entity, SharedString, TestAppContext};
use project::modifier::ConstantMode;
use project::Vec2;

fn setup_test_window(cx: &mut TestAppContext) -> (Entity<Root>, Entity<AppView>) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        Theme::change(ThemeMode::Dark, None, cx);
        assert_eq!(cx.theme().mode, ThemeMode::Dark);
    });

    let mut app_view_entity = None;
    let (root, _window) = cx.add_window_view(|window, cx| {
        window.activate_window();
        window.set_window_title("Motion Compositor");
        let view = cx.new(|cx| AppView::new(window, cx));
        app_view_entity = Some(view.clone());
        Root::new(view, window, cx)
    });

    (root, app_view_entity.expect("AppView created"))
}

/// Constant-output graph: proves a bound graph EXECUTED on a path
/// (base value is replaced, not merely read).
fn const_graph(v: f32) -> project::modifier::ModifierGraph {
    use project::modifier::{ModifierGraph, ModifierNode, NodeConnection, NodeKind};
    ModifierGraph {
        nodes: vec![
            ModifierNode::new(
                "c",
                0.0,
                0.0,
                NodeKind::Constant {
                    mode: ConstantMode::Float,
                    value: v,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                },
            ),
            ModifierNode::new("out", 420.0, 140.0, NodeKind::Output),
        ],
        connections: vec![NodeConnection::new("c", "value", "out", "result")],
    }
}

#[path = "main_tests/effects.rs"]
mod effects;
#[path = "main_tests/layers.rs"]
mod layers;
#[path = "main_tests/misc.rs"]
mod misc;
#[path = "main_tests/timeline.rs"]
mod timeline;
#[path = "main_tests/widget.rs"]
mod widget;
