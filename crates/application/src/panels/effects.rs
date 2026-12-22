// Split from panels.rs (Phase 3): shared helpers stay in mod.rs.
use super::*;
use crate::state::EditorState;
use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex, StyledExt, TestSupportExt};
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::ActiveTheme;
use project::shader::presets as shader_presets;
use project::{Color, EffectType};
use std::collections::HashSet;

// --- 4. Effects Panel ---

pub struct EffectsPanel {
    focus_handle: FocusHandle,
    state: Option<Entity<EditorState>>,
    _subscription: Option<Subscription>,
    /// Collapsed effect categories (all collapsed by default — click a
    /// header to expand, After Effects-style accordion).
    collapsed: HashSet<&'static str>,
    pub last_selected_id: Option<String>,
    /// Live search query filtering the browser list below.
    pub search_query: String,
    /// When true, only GPU-backed effects are listed.
    pub gpu_only: bool,
    /// Last applied plug-in id (selected-row highlight).
    pub last_applied_id: Option<String>,
    /// Plug-in registry revision this panel last saw (installed effects).
    last_plugins_rev: u64,
}

impl EffectsPanel {
    /// Category keys in display order (all start collapsed).
    /// Derived from the live `OfxCategory` list so new categories
    /// default to collapsed too — never a stale hard-coded set.
    fn all_collapsed() -> HashSet<&'static str> {
        [
            project::OfxCategory::Blur,
            project::OfxCategory::Color,
            project::OfxCategory::Light,
            project::OfxCategory::Key,
            project::OfxCategory::Distort,
            project::OfxCategory::Stylize,
            project::OfxCategory::Noise,
            project::OfxCategory::Generate,
            project::OfxCategory::Spatial,
            project::OfxCategory::Cleanup,
            project::OfxCategory::Text,
            project::OfxCategory::Custom,
        ]
        .iter()
        .map(|c| ofx_category_key(*c))
        .collect()
    }

    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            state: None,
            _subscription: None,
            collapsed: Self::all_collapsed(),
            last_selected_id: None,
            search_query: String::new(),
            gpu_only: false,
            last_applied_id: None,
            last_plugins_rev: 0,
        }
    }

    pub fn new_with_state(state: Entity<EditorState>, cx: &mut Context<Self>) -> Self {
        let last_selected_id = state.read(cx).selected_layer_id.clone();
        let last_plugins_rev = state.read(cx).plugins_rev;
        let _subscription = cx.observe(&state, |this, state, cx| {
            let cur_sel = state.read(cx).selected_layer_id.clone();
            let rev = state.read(cx).plugins_rev;
            if this.last_selected_id != cur_sel || this.last_plugins_rev != rev {
                this.last_selected_id = cur_sel;
                this.last_plugins_rev = rev;
                cx.notify();
            }
        });
        Self {
            focus_handle: cx.focus_handle(),
            state: Some(state),
            _subscription: Some(_subscription),
            collapsed: Self::all_collapsed(),
            last_selected_id,
            search_query: String::new(),
            gpu_only: false,
            last_applied_id: None,
            last_plugins_rev,
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    /// Expand an effect category (accordion + test helper).
    pub fn expand_category(&mut self, key: &'static str) {
        self.collapsed.remove(key);
    }

    /// True when the category is collapsed (all are by default).
    pub fn is_collapsed(&self, key: &str) -> bool {
        self.collapsed.contains(key)
    }
}

impl EventEmitter<PanelEvent> for EffectsPanel {}

impl Focusable for EffectsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// True when the plug-in has a real GPU fast path in this build:
/// Gaussian blur (compute shader), Drop Shadow / Outer Glow (multi-stage
/// aura chain), the parity-audited stock chain
/// (`renderer::CHAIN_SAFE_STOCK`), and the ported built-in color ops
/// (`renderer::CHAIN_SAFE_BUILTIN`). Everything else previews on CPU.
fn effect_gpu_accelerated(plugin_id: &str) -> bool {
    if plugin_id == "net.sf.openfx.blur" {
        return true;
    }
    if plugin_id == "net.sf.openfx.drop_shadow" || plugin_id == "net.sf.openfx.outer_glow" {
        return true;
    }
    if matches!(
        plugin_id,
        "net.sf.openfx.tint"
            | "net.sf.openfx.brightness_contrast"
            | "net.sf.openfx.levels"
            | "net.sf.openfx.hue_saturation"
            | "net.sf.openfx.invert"
            | "net.sf.openfx.exposure"
            | "net.sf.openfx.vibrance"
            | "net.sf.openfx.chroma_key"
            | "net.sf.openfx.luma_key"
            | "net.sf.openfx.swap_color"
            | "net.sf.openfx.vignette"
            | "net.sf.openfx.displacement"
            | "net.sf.openfx.warp"
            | "net.sf.openfx.oil_paint"
            | "net.sf.openfx.inner_glow"
            | "net.sf.openfx.inner_shadow"
            | "net.sf.openfx.rim_light"
    ) {
        return true;
    }
    project::stock_from_id(plugin_id).is_some_and(|p| renderer::CHAIN_SAFE_STOCK.contains(&p))
}

// Row needs both entity handles for its apply + highlight click handler.
struct EffectItemRowArgs<'a> {
    id_str: &'a str,
    title: &'a str,
    effect_type: EffectType,
    state: &'a Option<Entity<EditorState>>,
    panel: &'a Entity<EffectsPanel>,
    plugin_id: &'a str,
    selected: bool,
    cx: &'a App,
}

fn effect_item_row(args: EffectItemRowArgs<'_>) -> impl IntoElement {
    let EffectItemRowArgs {
        id_str,
        title,
        effect_type,
        state,
        panel,
        plugin_id,
        selected,
        cx,
    } = args;
    let mut row = h_flex()
        .id(SharedString::from(format!("effect_item_{id_str}")))
        .test_support()
        .px_3()
        .py_1()
        .rounded_sm()
        .items_center()
        .justify_between()
        .cursor_pointer();
    if selected {
        row = row
            .bg(cx.theme().accent)
            .text_color(cx.theme().accent_foreground);
    } else {
        row = row.hover(|s| s.bg(cx.theme().muted));
    }

    if let Some(state) = state {
        let state = state.clone();
        let panel = panel.clone();
        let et = effect_type.clone();
        let pid = plugin_id.to_string();
        row = row.on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
            state.update(cx, |s, cx| {
                let _ = s.add_effect_to_selected_layer(et.clone());
                cx.notify();
            });
            panel.update(cx, |this, cx| {
                this.last_applied_id = Some(pid.clone());
                cx.notify();
            });
        });
    }

    row.child(
        h_flex()
            .gap_1p5()
            .items_center()
            .child(icon_box(IconName::Sparkles))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().foreground)
                    .child(title.to_string()),
            ),
    )
    .child(
        h_flex()
            .gap_1()
            .items_center()
            .text_xs()
            .children(effect_gpu_accelerated(plugin_id).then(|| {
                div()
                    .id(SharedString::from(format!("effect_gpu_{id_str}")))
                    .test_support()
                    .px_1()
                    .rounded_sm()
                    .bg(ae::dove())
                    .text_color(ae::on_neutral())
                    .child("GPU")
            }))
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .text_color(cx.theme().primary)
                    .child(icon_box(IconName::Plus))
                    .child("Add"),
            ),
    )
}

/// Collapsible category header (After Effects-style accordion): icon,
/// label, live effect count, chevron. Clicking toggles the category;
/// categories start collapsed.
fn category_header(
    key: &'static str,
    title: &'static str,
    icon: IconName,
    count: usize,
    expanded: bool,
    panel: &Entity<EffectsPanel>,
    cx: &App,
) -> impl IntoElement {
    let p_toggle = panel.clone();
    h_flex()
        .id(SharedString::from(format!("effect_category_{key}")))
        .test_support()
        .px_2()
        .py_1()
        .gap_1p5()
        .items_center()
        .font_semibold()
        .text_xs()
        .text_color(cx.theme().foreground)
        .cursor_pointer()
        .rounded_sm()
        .hover(|s| s.bg(cx.theme().muted))
        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
            p_toggle.update(cx, |this, cx| {
                if this.collapsed.contains(key) {
                    this.collapsed.remove(key);
                } else {
                    this.collapsed.insert(key);
                }
                cx.notify();
            });
        })
        .child(icon_box(icon))
        .child(title)
        .child(
            div()
                .id(SharedString::from(format!("effect_category_count_{key}")))
                .test_support()
                .flex_1()
                .text_right()
                .font_normal()
                .text_color(cx.theme().muted_foreground)
                .child(format!("{count}")),
        )
        .child(
            div()
                .w_4()
                .text_right()
                .text_color(cx.theme().muted_foreground)
                .child(if expanded { "⌄" } else { "›" }),
        )
}

/// Stable accordion key per OFX category (matches the test hooks).
fn ofx_category_key(cat: project::OfxCategory) -> &'static str {
    match cat {
        project::OfxCategory::Blur => "blur",
        project::OfxCategory::Color => "color",
        project::OfxCategory::Light => "light",
        project::OfxCategory::Key => "keying",
        project::OfxCategory::Distort => "distort",
        project::OfxCategory::Stylize => "stylize",
        project::OfxCategory::Noise => "noise",
        project::OfxCategory::Generate => "generate",
        project::OfxCategory::Spatial => "spatial",
        project::OfxCategory::Cleanup => "cleanup",
        project::OfxCategory::Text => "text",
        project::OfxCategory::Custom => "custom",
    }
}

/// Accordion icon per OFX category.
fn ofx_category_icon(cat: project::OfxCategory) -> IconName {
    match cat {
        project::OfxCategory::Blur => IconName::SlidersHorizontal,
        project::OfxCategory::Color => IconName::Palette,
        project::OfxCategory::Light => IconName::Sun,
        project::OfxCategory::Key => IconName::Scissors,
        project::OfxCategory::Distort => IconName::WandSparkles,
        project::OfxCategory::Stylize => IconName::Sparkles,
        project::OfxCategory::Noise => IconName::Film,
        project::OfxCategory::Generate => IconName::Plus,
        project::OfxCategory::Spatial => IconName::Move,
        project::OfxCategory::Cleanup => IconName::Circle,
        project::OfxCategory::Text => IconName::Type,
        project::OfxCategory::Custom => IconName::Code,
    }
}

/// Default-constructed template for a registry plug-in id: legacy ctors
/// for the hand-rolled suite, descriptor-built stock for everything else.
pub(crate) fn effect_template_for(plugin_id: &str) -> Option<EffectType> {
    if let Some(plugin) = project::stock_from_id(plugin_id) {
        return Some(EffectType::Stock {
            plugin,
            params: EffectType::stock_params(plugin),
            colors: EffectType::stock_colors(plugin),
        });
    }
    Some(match plugin_id {
        "net.sf.openfx.blur" => EffectType::gaussian_blur(10.0),
        "net.sf.openfx.sharpen" => EffectType::sharpen(50.0, 2.0),
        "net.sf.openfx.brightness_contrast" => EffectType::brightness_contrast(15.0, 10.0),
        "net.sf.openfx.levels" => EffectType::levels(0.0, 255.0, 1.0, 0.0, 255.0),
        "net.sf.openfx.hue_saturation" => EffectType::hue_saturation(0.0, 0.0, 0.0),
        "net.sf.openfx.tint" => EffectType::tint(Color::BLACK, Color::WHITE, 100.0),
        "net.sf.openfx.invert" => EffectType::invert(100.0),
        "net.sf.openfx.exposure" => EffectType::exposure(0.0),
        "net.sf.openfx.vibrance" => EffectType::vibrance(30.0),
        "net.sf.openfx.chroma_key" => {
            EffectType::chroma_key(Color::from_hex("#00FF00").unwrap(), 30.0, 10.0)
        }
        "net.sf.openfx.luma_key" => EffectType::luma_key(20.0, 10.0),
        "net.sf.openfx.swap_color" => EffectType::swap_color(
            Color::from_hex("#00FF00").unwrap(),
            Color::from_hex("#FF0000").unwrap(),
            30.0,
            10.0,
        ),
        "net.sf.openfx.drop_shadow" => EffectType::drop_shadow(8.0, 45.0, 10.0, 75.0, Color::BLACK),
        "net.sf.openfx.outer_glow" => {
            EffectType::outer_glow(20.0, 0.0, 75.0, Color::rgb(0.3, 0.8, 1.0), 50.0)
        }
        "net.sf.openfx.displacement" => EffectType::displacement(50.0, 50.0),
        "net.sf.openfx.perspective" => EffectType::perspective(0.0, 0.0),
        "net.sf.openfx.tiler" => EffectType::tiler(2.0, 2.0),
        "net.sf.openfx.warp" => EffectType::warp(30.0, 1.0),
        "net.sf.openfx.puppet" => EffectType::puppet(),
        "net.sf.openfx.bloom" => EffectType::bloom(40.0, 10.0),
        "net.sf.openfx.vignette" => EffectType::vignette(50.0, 50.0),
        "net.sf.openfx.cel_shading" => EffectType::cel_shading(4.0, 60.0),
        "net.sf.openfx.custom.tone_curve" => EffectType::curves(),
        "net.sf.openfx.oil_paint" => EffectType::oil_paint(2.0, 100.0),
        "net.sf.openfx.match_color" => EffectType::match_color(100.0),
        "net.sf.openfx.match_light" => EffectType::match_light(100.0),
        "net.sf.openfx.inner_glow" => EffectType::inner_glow(40.0, 75.0, Color::WHITE),
        "net.sf.openfx.inner_shadow" => {
            EffectType::inner_shadow(12.0, 135.0, 30.0, 50.0, 70.0, Color::BLACK)
        }
        "net.sf.openfx.dither" => EffectType::dither(100.0, 8.0),
        "net.sf.openfx.rim_light" => EffectType::rim_light(135.0, 30.0, Color::WHITE, 80.0),
        "net.sf.openfx.trim_path" => EffectType::trim_path(0.0, 100.0, 0.0),
        "net.sf.openfx.sine_path" => EffectType::sine_path(20.0, 1.0, 0.0),
        "net.sf.openfx.instance_path" => EffectType::instance_path(5.0, 100.0, 0.0, 100.0, 100.0),
        "net.sf.openfx.noise" => EffectType::noise_generator(25.0, true),
        "net.sf.openfx.checkerboard" => EffectType::checkerboard(32.0, Color::BLACK, Color::WHITE),
        "net.sf.openfx.gradient_ramp" => {
            EffectType::gradient_ramp(Color::BLACK, Color::rgb(0.9, 0.3, 0.1), 90.0)
        }
        "net.sf.openfx.text_outline" => EffectType::text_outline(3.0, Color::BLACK),
        "net.sf.openfx.text_bevel" => EffectType::text_bevel(60.0, 30.0),
        "net.sf.openfx.text_split_animator" => EffectType::text_split_animator(),
        "net.sf.openfx.custom.glsl" => {
            EffectType::glsl_shader(project::Effect::default_glsl_code(), 1.0, 50.0, 1.0, 100.0)
        }
        "net.sf.openfx.custom.shader_lab" => EffectType::shader_lab(shader_presets::GRADE),
        "net.sf.openfx.custom.node_graph" => EffectType::NodeGraph {
            graph: Some(project::ModifierGraph::default_passthrough()),
        },
        _ => return None,
    })
}

/// Installed effect package row: applies a Shader Lab effect named after the
/// package. The package source is embedded in the project, so removing the
/// package later keeps the effect working.
fn installed_effect_item_row(
    pkg: &project::plugin::InstalledEffect,
    state: &Option<Entity<EditorState>>,
    panel: &Entity<EffectsPanel>,
    plugin_id: &str,
    selected: bool,
    cx: &App,
) -> impl IntoElement {
    let mut row = h_flex()
        .id(SharedString::from(format!(
            "installed_effect_item_{}",
            pkg.file
        )))
        .test_support()
        .px_3()
        .py_1()
        .rounded_sm()
        .items_center()
        .justify_between()
        .cursor_pointer();
    if selected {
        row = row
            .bg(cx.theme().accent)
            .text_color(cx.theme().accent_foreground);
    } else {
        row = row.hover(|s| s.bg(cx.theme().muted));
    }
    if let Some(state) = state {
        let state = state.clone();
        let panel = panel.clone();
        let name = pkg.name.clone();
        let source = pkg.source.clone();
        let pid = plugin_id.to_string();
        row = row.on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
            state.update(cx, |s, cx| {
                let _ = s.add_installed_effect_to_selected_layer(&name, &source);
                cx.notify();
            });
            panel.update(cx, |this, cx| {
                this.last_applied_id = Some(pid.clone());
                cx.notify();
            });
        });
    }
    row.child(
        h_flex()
            .gap_1p5()
            .items_center()
            .child(icon_box(IconName::Sparkles))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().foreground)
                    .child(pkg.name.clone()),
            )
            .child(
                div()
                    .px_1()
                    .rounded_sm()
                    .bg(cx.theme().muted)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(pkg.category.clone()),
            ),
    )
    .child(
        h_flex()
            .gap_1()
            .items_center()
            .text_xs()
            .text_color(cx.theme().primary)
            .child(icon_box(IconName::Plus))
            .child("Add"),
    )
}

impl Render for EffectsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = cx.entity().clone();
        let is_open = |key: &str| !self.collapsed.contains(key);

        // Live search input (retained across renders so typing keeps focus).
        let panel_for_search = cx.entity().clone();
        let search_input = window.use_keyed_state("effects_search_input", cx, move |window, cx| {
            let input =
                cx.new(|cx| InputState::new(window, cx).placeholder("Search Effects & Presets..."));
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
        let query = self.search_query.trim().to_lowercase();
        let matches_query = |label: &str, id: &str| {
            query.is_empty()
                || label.to_lowercase().contains(&query)
                || id.to_lowercase().contains(&query)
        };
        let gpu_only = self.gpu_only;
        let last_applied = self.last_applied_id.clone();
        // Installed effect packages (enabled only) ride above the built-ins.
        let state_entity = self.state.clone();
        let installed: Vec<project::plugin::InstalledEffect> = state_entity
            .as_ref()
            .map(|s| {
                s.read(cx)
                    .installed_effects
                    .iter()
                    .filter(|e| e.enabled && matches_query(&e.name, &e.file))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let installed_total = state_entity
            .as_ref()
            .map(|s| {
                s.read(cx)
                    .installed_effects
                    .iter()
                    .filter(|e| e.enabled)
                    .count()
            })
            .unwrap_or(0);
        const CATS: [project::OfxCategory; 12] = [
            project::OfxCategory::Blur,
            project::OfxCategory::Color,
            project::OfxCategory::Light,
            project::OfxCategory::Key,
            project::OfxCategory::Distort,
            project::OfxCategory::Stylize,
            project::OfxCategory::Noise,
            project::OfxCategory::Generate,
            project::OfxCategory::Spatial,
            project::OfxCategory::Cleanup,
            project::OfxCategory::Text,
            project::OfxCategory::Custom,
        ];
        // An entry is listable when it has a template (same rule as the
        // coverage test) and passes the active query + GPU filters.
        let visible_in =
            |cat: project::OfxCategory| -> Vec<(&'static project::OfxEffectDescriptor, EffectType)> {
                project::ofx_in_category(cat)
                    .into_iter()
                    .filter_map(|desc| effect_template_for(desc.id).map(|t| (desc, t)))
                    .filter(|(desc, _)| {
                        matches_query(desc.label, desc.id)
                            && (!gpu_only || effect_gpu_accelerated(desc.id))
                    })
                    .collect()
            };
        let total_count: usize = CATS
            .iter()
            .flat_map(|c| project::ofx_in_category(*c))
            .filter(|desc| effect_template_for(desc.id).is_some())
            .count();

        // Registry-driven accordion: every row comes from the OFX suites
        // (`project::ofx`), so new plug-ins appear with zero panel code.
        // Each row creates exactly the plug-in it names.
        let mut cats = v_flex()
            .id("effects_categories")
            .test_support()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_2()
            .gap_1();

        if !installed.is_empty() {
            cats = cats.child(category_header(
                "installed_effects",
                "Installed",
                IconName::Sparkles,
                installed.len(),
                true,
                &panel,
                cx,
            ));
            for pkg in &installed {
                let id = format!("installed:{}", pkg.file);
                cats = cats.child(installed_effect_item_row(
                    pkg,
                    &state_entity,
                    &panel,
                    &id,
                    last_applied.as_deref() == Some(id.as_str()),
                    cx,
                ));
            }
        }

        for cat in CATS {
            let key = ofx_category_key(cat);
            let visible = visible_in(cat);
            // A non-empty query (or the GPU filter) auto-opens categories
            // that contain hits; categories with no visible rows are hidden.
            if visible.is_empty() {
                continue;
            }
            let open = is_open(key) || !query.is_empty() || gpu_only;
            let count = visible.len();
            cats = cats.child(category_header(
                key,
                cat.label(),
                ofx_category_icon(cat),
                count,
                open,
                &panel,
                cx,
            ));
            if open {
                for (desc, template) in visible {
                    let slug = desc.id.rsplit('.').next().unwrap_or(desc.id);
                    cats = cats.child(effect_item_row(EffectItemRowArgs {
                        id_str: slug,
                        title: desc.label,
                        effect_type: template,
                        state: &self.state,
                        panel: &panel,
                        plugin_id: desc.id,
                        selected: last_applied.as_deref() == Some(desc.id),
                        cx,
                    }));
                }
            }
        }

        let gpu_pill = |active: bool, id: &'static str, label: &'static str| {
            let p = panel.clone();
            let mut pill = h_flex()
                .id(id)
                .test_support()
                .px_2()
                .py_0p5()
                .rounded_full()
                .text_xs()
                .cursor_pointer();
            if active {
                pill = pill
                    .bg(cx.theme().primary)
                    .text_color(cx.theme().primary_foreground);
            } else {
                pill = pill
                    .bg(cx.theme().muted)
                    .text_color(cx.theme().muted_foreground)
                    .hover(|s| s.text_color(cx.theme().foreground));
            }
            pill.child(label)
                .on_mouse_down(MouseButton::Left, move |_e, _w, cx| {
                    p.update(cx, |this, cx| {
                        this.gpu_only = id == "effects_filter_gpu" && !active;
                        cx.notify();
                    });
                })
        };

        div()
            .id("effects_panel")
            .test_support()
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            // Search / Filter
            .child(
                v_flex()
                    .px_3()
                    .py_2()
                    .gap_1p5()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().secondary)
                    .child(
                        div()
                            .flex_1()
                            .id("effects_search_input")
                            .test_support()
                            .child(Input::new(&search_input.read(cx).0)),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(gpu_pill(!gpu_only, "effects_filter_all", "All"))
                            .child(gpu_pill(gpu_only, "effects_filter_gpu", "GPU")),
                    ),
            )
            // Effects Category List (collapsible accordion)
            .child(cats)
            // Footer: live count of applicable built-ins.
            .child(
                h_flex()
                    .px_3()
                    .py_1()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .gap_1p5()
                    .items_center()
                    .child(icon_box(IconName::Sparkles))
                    .child(format!(
                        "{total_count} built-in • {installed_total} installed • install more in Plugins"
                    )),
            )
    }
}

impl BasePanel for EffectsPanel {
    fn panel_name(&self) -> &'static str {
        "effects"
    }
}

impl Panel for EffectsPanel {
    fn tab_name(&self, _cx: &App) -> Option<SharedString> {
        Some("Effects".into())
    }

    fn title(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        "Effects & Presets"
    }
}
