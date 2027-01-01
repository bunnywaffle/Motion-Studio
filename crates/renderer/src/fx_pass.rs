//! Native wgpu effect passes: run any WGSL filter on the GPU.
//!
//! [`FxPass`] is a generic fullscreen-triangle pass: source texture +
//! sampler + one uniform block. Each stock effect maps to a WGSL body plus
//! packed uniforms via [`fx_source_for`] / [`pack_stock_uniforms`], so the
//! whole catalogue runs natively on wgpu (export path) with the same math
//! the CPU preview uses. Multi-tap spatial effects (blurs, morphology,
//! unsharp) run as multi-pass or CPU convolution â€” see each kernel's docs.

use crate::device::{GpuContext, RenderTarget};
use bytemuck::{Pod, Zeroable};
pub use project::stock::CHAIN_SAFE_STOCK;
use project::StockPlugin;

/// Uniform block shared by every stock WGSL twin: 16 param floats, 4 RGBA
/// color slots (stock `colors`, descriptor defaults when the project
/// predates the slot), then `(time_s, width_px, height_px, pad_px)` where
/// the dims are the raw storage size including padding and `pad_px` is the
/// transparent border on each side.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct FxUniforms {
    pub params: [[f32; 4]; 16],
    pub colors: [[f32; 4]; 4],
    pub misc: [f32; 4],
}

impl FxUniforms {
    /// Pack evaluated scalar params + color slots + frame context.
    pub fn pack(
        params: &[f32],
        colors: &[[f32; 4]],
        time_s: f32,
        w: f32,
        h: f32,
        seed: f32,
    ) -> Self {
        let mut p = [[0.0f32; 4]; 16];
        for (i, v) in params.iter().take(64).enumerate() {
            p[i / 4][i % 4] = *v;
        }
        let mut c = [[0.0f32; 4]; 4];
        for (i, v) in colors.iter().take(4).enumerate() {
            c[i] = *v;
        }
        Self {
            params: p,
            colors: c,
            misc: [time_s, w, h, seed],
        }
    }
}

/// Fullscreen-triangle vertex stage shared by all effect passes.
pub const FX_VERT: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(positions[vi], 0.0, 1.0);
    out.uv = vec2<f32>(positions[vi].x * 0.5 + 0.5, 0.5 - positions[vi].y * 0.5);
    return out;
}
"#;

/// Bindings shared by every pass: texture(0), sampler(1), uniforms(2).
pub const FX_BINDINGS_WGSL: &str = r#"
struct FxUniforms {
    params: array<vec4<f32>, 16>,
    colors: array<vec4<f32>, 4>,
    misc: vec4<f32>,
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;
@group(0) @binding(2) var<uniform> u: FxUniforms;
"#;

/// Build a complete fragment-stage source for one effect body: samples the
/// source texture, runs `main_call` (which must assign `color`), and
/// returns it. `uv_calls` run first for pre-sample remaps.
/// Content hash for a graph (pass-cache key; `# ponytail:` Debug-format —
/// graphs are tiny, collisions astronomically unlikely, zero plumbing).
pub fn graph_key_of(graph: &project::ModifierGraph) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    graph.hash(&mut h);
    h.finish()
}

/// 8-tap ring average of the source around `uv` (Glow halo).
pub const FX_RING_WGSL: &str = r#"fn fx_ring(uv: vec2<f32>, r: f32) -> vec4<f32> {
    var s = vec4<f32>(0.0);
    s = s + textureSample(src_tex, src_sampler, uv + vec2<f32>(r, 0.0));
    s = s + textureSample(src_tex, src_sampler, uv - vec2<f32>(r, 0.0));
    s = s + textureSample(src_tex, src_sampler, uv + vec2<f32>(0.0, r));
    s = s + textureSample(src_tex, src_sampler, uv - vec2<f32>(0.0, r));
    let d = r * 0.7071;
    s = s + textureSample(src_tex, src_sampler, uv + vec2<f32>(d, d));
    s = s + textureSample(src_tex, src_sampler, uv + vec2<f32>(-d, d));
    s = s + textureSample(src_tex, src_sampler, uv + vec2<f32>(d, -d));
    s = s + textureSample(src_tex, src_sampler, uv - vec2<f32>(d, d));
    return s * 0.125;
}
"#;

/// 8-tap ring of the bright pass (Bloom halo): taps gated at `th`.
pub const FX_BRIGHT_RING_WGSL: &str = r#"fn fx_bright_ring(uv: vec2<f32>, r: f32, th: f32) -> vec4<f32> {
    var s = vec4<f32>(0.0);
    let t0 = vec4<f32>(th);
    let d = r * 0.7071;
    s = s + max(vec4<f32>(0.0), textureSample(src_tex, src_sampler, uv + vec2<f32>(r, 0.0)) - t0);
    s = s + max(vec4<f32>(0.0), textureSample(src_tex, src_sampler, uv - vec2<f32>(r, 0.0)) - t0);
    s = s + max(vec4<f32>(0.0), textureSample(src_tex, src_sampler, uv + vec2<f32>(0.0, r)) - t0);
    s = s + max(vec4<f32>(0.0), textureSample(src_tex, src_sampler, uv - vec2<f32>(0.0, r)) - t0);
    s = s + max(vec4<f32>(0.0), textureSample(src_tex, src_sampler, uv + vec2<f32>(d, d)) - t0);
    s = s + max(vec4<f32>(0.0), textureSample(src_tex, src_sampler, uv + vec2<f32>(-d, d)) - t0);
    s = s + max(vec4<f32>(0.0), textureSample(src_tex, src_sampler, uv + vec2<f32>(d, -d)) - t0);
    s = s + max(vec4<f32>(0.0), textureSample(src_tex, src_sampler, uv - vec2<f32>(d, d)) - t0);
    return s * 0.125;
}
"#;

/// Content-UV prelude: pass inputs carry a transparent padding border for
/// spatial effects. Effect math runs in content coordinates (0..1 across
/// the content rect, res = content dims) and maps back to raw storage.
pub const FX_PAD_WGSL: &str = r#"fn fx_raw_res() -> vec2<f32> {
    return max(vec2<f32>(u.misc.y, u.misc.z), vec2<f32>(1.0));
}
fn fx_pad_px() -> f32 {
    return max(u.misc.w, 0.0);
}
fn fx_content_res() -> vec2<f32> {
    return max(fx_raw_res() - vec2<f32>(2.0 * fx_pad_px()), vec2<f32>(1.0));
}
fn fx_c2b(uv: vec2<f32>) -> vec2<f32> {
    return (uv * fx_content_res() + vec2<f32>(fx_pad_px())) / fx_raw_res();
}
fn fx_b2c(uv: vec2<f32>) -> vec2<f32> {
    return (uv * fx_raw_res() - vec2<f32>(fx_pad_px())) / fx_content_res();
}
fn fx_sample(uv: vec2<f32>) -> vec4<f32> {
    return textureSample(src_tex, src_sampler, fx_c2b(uv));
}
fn fx_sample_raw(uv: vec2<f32>) -> vec4<f32> {
    return textureSample(src_tex, src_sampler, uv);
}
fn fx_load(px: vec2<i32>, level: i32) -> vec4<f32> {
    let p = vec2<i32>(i32(round(fx_pad_px())), i32(round(fx_pad_px())));
    return textureLoad(src_tex, px + p, level);
}
fn fx_in_content(uv: vec2<f32>) -> bool {
    return uv.x >= 0.0 && uv.y >= 0.0 && uv.x <= 1.0 && uv.y <= 1.0;
}
"#;

/// Vectorized value noise for the Noise graph node (per-lane hash +
/// smoothstep interpolation, mirroring the CPU `hash11` shape). `ponytail:`
/// the GPU hash is a 32-bit variant — the CPU's 64-bit trick has no f64
/// mirror in WGSL, so noise *values* differ from the CPU path (shape
/// matches). Same documented CPU/GPU divergence class as Wgsl.
pub const FX_NOISE_WGSL: &str = r#"fn fx_hash11(x: vec4<f32>) -> vec4<f32> {
    var n = bitcast<vec4<u32>>(vec4<i32>(floor(x)));
    n = n ^ (n >> vec4<u32>(16u));
    n = n * vec4<u32>(0x9e3779b9u);
    n = n ^ (n >> vec4<u32>(13u));
    n = n * vec4<u32>(0x85ebca6bu);
    n = n ^ (n >> vec4<u32>(16u));
    let h = vec4<f32>(n) / 4294967295.0;
    return h * 2.0 - 1.0;
}
fn fx_noise(p: vec4<f32>, freq: vec4<f32>, amp: vec4<f32>) -> vec4<f32> {
    let x = p * freq;
    let i0 = floor(x);
    let fr = x - i0;
    let sm = fr * fr * (vec4<f32>(3.0) - fr * 2.0);
    let h0 = fx_hash11(i0);
    let h1 = fx_hash11(i0 + vec4<f32>(1.0));
    return (h0 + (h1 - h0) * sm) * amp;
}
"#;

fn fx_rewrite_buf_space(src: &str) -> String {
    // Every twin samples in content UV / content pixel space; route through
    // the padded-storage helpers. Prefix replacement keeps the call's own
    // closing paren.
    src.replace("textureSample(src_tex, src_sampler, ", "fx_sample(")
        .replace("textureLoad(src_tex, ", "fx_load(")
}

pub fn fx_fragment_src(effect_body: &str, uv_calls: &[&str], main_call: &str) -> String {
    fx_fragment_src_mode(effect_body, uv_calls, main_call, false)
}

/// Like fx_fragment_src, with content_only: operations whose CPU
/// kernel runs on the unpadded content rect only must leave the padding
/// texels untouched (preserving raw input there).
pub fn fx_fragment_src_mode(
    effect_body: &str,
    uv_calls: &[&str],
    main_call: &str,
    content_only: bool,
) -> String {
    let body = fx_rewrite_buf_space(effect_body);
    let main_call = fx_rewrite_buf_space(main_call);
    let mut src = String::from(FX_BINDINGS_WGSL);
    src.push_str(FX_PAD_WGSL);
    src.push_str(&body);
    src.push_str(
        r#"
@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let cuv = fx_b2c(in.uv);
    var uv = cuv;
"#,
    );
    for call in uv_calls {
        src.push_str("    uv = ");
        src.push_str(&fx_rewrite_buf_space(call));
        src.push_str(";\n");
    }
    src.push_str("    var color = fx_sample(uv);\n    color = ");
    src.push_str(&main_call);
    src.push_str(";\n");
    if content_only {
        src.push_str(
            "    if (!fx_in_content(cuv)) {\n        color = fx_sample_raw(in.uv);\n    }\n",
        );
    }
    src.push_str("    return color;\n}\n");
    src
}

/// Generic single-pass effect runner. The WGSL source must define
/// `vs_main`/`fs_main` with the `FxUniforms` block above (see
/// [`fx_fragment_src`]).
pub struct FxPass {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Packed float params for graph passes (empty for stock/builtin).
    pub graph_params: Vec<f32>,
}

impl FxPass {
    /// Compile a pass. Returns `Err` with the naga message on bad WGSL.
    pub fn new(
        gpu: &GpuContext,
        target_format: wgpu::TextureFormat,
        label: &str,
        wgsl: &str,
    ) -> Result<Self, String> {
        naga::front::wgsl::parse_str(wgsl)
            .map_err(|e| format!("fx pass {label} WGSL invalid: {e:?}"))?;
        let shader = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(wgsl.into()),
            });
        let bind_group_layout =
            gpu.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some(label),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 2,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                    ],
                });
        let pipeline_layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[&bind_group_layout],
                push_constant_ranges: &[],
            });
        let pipeline = gpu
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target_format,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    unclipped_depth: false,
                    conservative: false,
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            });
        let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some(label),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        Ok(Self {
            pipeline,
            bind_group_layout,
            sampler,
            graph_params: Vec::new(),
        })
    }

    /// WGSL twin for one stock plug-in: (kernel body, call template, needs
    /// the shared resampling prelude). Templates read `u.params` / `u.colors`
    /// slots and the `RES` placeholder; callers substitute them. One table
    /// serves both the per-effect pass and the node-graph twins.
    fn stock_twin(plugin: StockPlugin) -> Option<(&'static str, &'static str, bool)> {
        use crate::effect_filters as ef;
        let (body, call, resample): (&str, &str, bool) = match plugin {
            StockPlugin::Posterize => (
                ef::stock_posterize().wgsl,
                "fx_stock_posterize(uv, color, u.params[0].x)",
                false,
            ),
            StockPlugin::Threshold => (
                ef::stock_threshold().wgsl,
                "fx_stock_threshold(uv, color, u.params[0].x, u.params[0].y)",
                false,
            ),
            StockPlugin::FilmGrain => (
                ef::stock_film_grain().wgsl,
                "fx_stock_film_grain(uv, color, u.params[0].x, u.misc.x, u.params[0].y)",
                false,
            ),
            StockPlugin::Flicker => (
                ef::stock_flicker().wgsl,
                "fx_stock_flicker(uv, color, u.params[0].x, u.params[0].y, u.misc.x)",
                false,
            ),
            StockPlugin::FractalNoise => (
                ef::stock_fractal_noise().wgsl,
                "fx_stock_fractal_noise(uv, color, u.params[0].x, u.params[0].z)",
                false,
            ),
            StockPlugin::Dust => (
                ef::stock_dust().wgsl,
                "fx_stock_dust(uv, color, u.params[0].x, u.params[0].y, u.misc.x)",
                false,
            ),
            StockPlugin::Scratches => (
                ef::stock_scratches().wgsl,
                "fx_stock_scratches(uv, color, u.params[0].x, u.misc.x)",
                false,
            ),
            StockPlugin::MeshWarp => (
                ef::stock_mesh_warp_resample().wgsl,
                "fx_stock_mesh_warp_c(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, RES)",
                true,
            ),
            StockPlugin::Scanlines => (
                ef::stock_scanlines().wgsl,
                "fx_stock_scanlines(uv, color, u.params[0].x, u.params[0].y, u.misc.z)",
                false,
            ),
            StockPlugin::Crop => (
                ef::stock_crop().wgsl,
                "fx_stock_crop(uv, color, u.params[0], vec2<f32>(u.misc.y, u.misc.z))",
                false,
            ),
            StockPlugin::TemperatureTint => (
                ef::stock_temperature_tint().wgsl,
                "fx_stock_temperature_tint(uv, color, u.params[0].xy)",
                false,
            ),
            StockPlugin::SpillSuppress => (
                ef::stock_spill_suppress().wgsl,
                "fx_stock_spill_suppress(uv, color, u.params[0].x)",
                false,
            ),
            StockPlugin::DifferenceKey => (
                ef::stock_difference_key().wgsl,
                "fx_stock_difference_key(uv, color, u.params[0].x, u.params[0].y, u.params[0].z)",
                false,
            ),
            StockPlugin::Wave => (
                ef::stock_wave_resample().wgsl,
                "fx_stock_wave_c(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, RES)",
                true,
            ),
            StockPlugin::Ripple => (
                ef::stock_ripple_resample().wgsl,
                "fx_stock_ripple_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::Twirl => (
                ef::stock_twirl_resample().wgsl,
                "fx_stock_twirl_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::Bulge => (
                ef::stock_bulge_resample().wgsl,
                "fx_stock_bulge_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::Spherize => (
                ef::stock_spherize_resample().wgsl,
                "fx_stock_spherize_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::LensDistortion => (
                ef::stock_lens_distortion_resample().wgsl,
                "fx_stock_lens_distortion_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::Mirror => (
                ef::stock_mirror_resample().wgsl,
                "fx_stock_mirror_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::Repeat => (
                ef::stock_repeat_resample().wgsl,
                "fx_stock_repeat_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                false,
            ),
            StockPlugin::Offset => (
                ef::stock_offset_resample().wgsl,
                "fx_stock_offset_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::Pixelate => (
                ef::stock_pixelate_resample().wgsl,
                "fx_stock_pixelate_c(uv, color, u.params[0].x, RES)",
                true,
            ),
            StockPlugin::Mosaic => (
                ef::stock_mosaic_resample().wgsl,
                "fx_stock_mosaic_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::ChromaticAberration => (
                ef::stock_chromatic_resample().wgsl,
                "fx_stock_chromatic_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::RgbSplit => (
                ef::stock_rgb_split_resample().wgsl,
                "fx_stock_rgb_split_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::Emboss => (
                ef::stock_emboss_resample().wgsl,
                "fx_stock_emboss_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::EdgeDetect => (
                ef::stock_edge_resample().wgsl,
                "fx_stock_edge_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::Cartoon => (
                ef::stock_cartoon_resample().wgsl,
                "fx_stock_cartoon_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::Halftone => (
                ef::stock_halftone_resample().wgsl,
                "fx_stock_halftone_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::Card3d => (
                ef::stock_card_3d_resample().wgsl,
                "fx_stock_card_3d_c(uv, color, u.params[0].xyz, u.params[1].xyz, u.params[2].xyz, RES)",
                true,
            ),
            StockPlugin::CornerPin => (
                ef::stock_corner_pin_resample().wgsl,
                "fx_stock_corner_pin_c(uv, color, u.params[0].xyz, u.params[1].xyz, u.params[2].xyz, RES)",
                true,
            ),
            StockPlugin::Reframe => (
                ef::stock_reframe_resample().wgsl,
                "fx_stock_reframe_c(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, RES)",
                true,
            ),
            StockPlugin::Liquify => (
                ef::stock_liquify_resample().wgsl,
                "fx_stock_liquify_c(uv, color, u.params[0].xy, u.params[0].z, u.params[0].w, u.params[1].x, RES)",
                true,
            ),
            StockPlugin::Halo => (
                ef::stock_halo().wgsl,
                "fx_stock_halo(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, RES)",
                false,
            ),
            StockPlugin::Streaks => (
                ef::stock_streaks().wgsl,
                "fx_stock_streaks(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, RES)",
                true,
            ),
            StockPlugin::LightRays => (
                ef::stock_light_rays().wgsl,
                "fx_stock_light_rays(uv, color, u.params[0], u.params[1], u.params[2], u.colors[0].rgb, RES)",
                true,
            ),
            StockPlugin::GodRays => (
                ef::stock_god_rays().wgsl,
                "fx_stock_god_rays(uv, color, u.params[0], u.params[1], u.params[2], u.colors[0].rgb, RES)",
                true,
            ),
            StockPlugin::LensFlare => (
                ef::stock_lens_flare().wgsl,
                "fx_stock_lens_flare(uv, color, u.params[0], u.params[1], u.params[2], u.colors[0].rgb, RES)",
                true,
            ),
            StockPlugin::PlasmaGen => (
                ef::stock_plasma().wgsl,
                "fx_stock_plasma(uv, color, u.colors[0].rgb, u.colors[1].rgb, u.params[0].x, u.misc.x, u.params[0].z)",
                false,
            ),
            StockPlugin::Particles => (
                ef::stock_particles().wgsl,
                "fx_stock_particles(uv, color, u.colors[0].rgb, u.params[0].x / 50.0, u.misc.x)",
                false,
            ),
            StockPlugin::Curves => (
                ef::stock_curves().wgsl,
                "fx_stock_curves(uv, color, u.params[0].xyzw, u.params[1].x)",
                false,
            ),
            StockPlugin::ColorBalance => (
                ef::stock_color_balance().wgsl,
                "fx_stock_color_balance(uv, color, vec3<f32>(u.params[0].x, u.params[0].y, u.params[0].z), vec3<f32>(u.params[0].w, u.params[1].x, u.params[1].y), vec3<f32>(u.params[1].z, u.params[1].w, u.params[2].x))",
                false,
            ),
            StockPlugin::ColorWheels => (
                ef::stock_color_wheels().wgsl,
                "fx_stock_color_wheels(uv, color, u.params[0].xyz)",
                false,
            ),
            StockPlugin::LightLeak => (
                ef::stock_light_leak().wgsl,
                "fx_stock_light_leak(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, RES)",
                false,
            ),
            StockPlugin::Solid => (
                ef::stock_solid().wgsl,
                "fx_stock_solid(uv, color, u.colors[0].rgb, u.params[0].x, u.params[0].y)",
                false,
            ),
            StockPlugin::GridGen => (
                ef::stock_grid().wgsl,
                "fx_stock_grid(uv, color, u.colors[0].rgb, u.params[0].x, u.params[0].y, u.params[0].z, RES)",
                false,
            ),
            StockPlugin::Shapes => (
                ef::stock_shapes().wgsl,
                "fx_stock_shapes(uv, color, u.colors[0].rgb, u.params[0].x, u.params[0].y, u.params[0].z, u.params[0].w, RES)",
                false,
            ),
            StockPlugin::Saber => (
                ef::stock_saber().wgsl,
                "fx_stock_saber(uv, color, u.params[0].x, u.params[0].y, u.params[1].x, u.params[1].y, u.params[1].z, u.params[1].w, u.params[2].x, u.params[2].y, u.params[2].z, u.params[2].w, u.colors[0].rgb, u.colors[1].rgb, u.colors[2].rgb, u.misc.x, RES)",
                false,
            ),
            StockPlugin::DirectionalBlur => (
                ef::stock_directional_blur_resample().wgsl,
                "fx_stock_directional_blur_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::MotionBlur => (
                ef::stock_motion_blur_resample().wgsl,
                "fx_stock_motion_blur_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            StockPlugin::RadialBlur => (
                ef::stock_radial_blur_resample().wgsl,
                "fx_stock_radial_blur_c(uv, color, u.params[0].x, u.params[0].y, 0.0, RES)",
                true,
            ),
            StockPlugin::ZoomBlur => (
                ef::stock_zoom_blur_resample().wgsl,
                "fx_stock_zoom_blur_c(uv, color, u.params[0].x, u.params[0].y, 1.0, RES)",
                true,
            ),
            StockPlugin::Bilateral => (
                ef::stock_bilateral_resample().wgsl,
                "fx_stock_bilateral_c(uv, color, u.params[0].x, u.params[0].y, RES)",
                true,
            ),
            _ => return None,
        };
        Some((body, call, resample))
    }

    /// Compile a pass for a supported stock plugin.
    pub fn for_stock(
        gpu: &GpuContext,
        plugin: StockPlugin,
        target_format: wgpu::TextureFormat,
    ) -> Result<Self, String> {
        let res = "fx_content_res()";
        let Some((body, call, resample)) = Self::stock_twin(plugin) else {
            return Err(format!(
                "No native WGSL pass implemented for stock plugin {:?}",
                plugin
            ));
        };
        let label = format!("FxPass_{:?}", plugin);
        let call = call.replace("RES", res);
        Self::compile_resample_mode(
            gpu,
            &label,
            target_format,
            body,
            &call,
            resample,
            Self::stock_content_only(plugin),
        )
    }

    /// CPU kernels for these run on the unpadded content rect only, so the
    /// GPU twin keeps raw padding untouched.
    fn stock_content_only(plugin: StockPlugin) -> bool {
        use StockPlugin as S;
        matches!(
            plugin,
            S::FilmGrain
                | S::Flicker
                | S::FractalNoise
                | S::Dust
                | S::Scratches
                | S::Scanlines
                | S::Crop
                | S::Mirror
                | S::Repeat
                | S::Offset
                | S::Pixelate
                | S::Mosaic
                | S::RgbSplit
                | S::Emboss
                | S::EdgeDetect
                | S::Cartoon
                | S::Halftone
                | S::Reframe
                | S::PlasmaGen
                | S::Particles
                | S::Solid
                | S::GridGen
                | S::Shapes
        )
    }

    /// Compile a pass for a built-in (non-stock) evaluated effect by its
    /// stable id: point color ops plus the CPU-exact resampling twins
    /// (`displacement`, `warp`) from [`crate::effect_filters`].
    pub fn for_builtin(
        gpu: &GpuContext,
        id: &str,
        target_format: wgpu::TextureFormat,
    ) -> Result<Self, String> {
        use crate::effect_filters as ef;
        // Fourth element: prepend the bilinear-exact resampling helper.
        let (body, call, resample): (&str, &str, bool) = match id {
            "brightness_contrast" => (
                ef::brightness_contrast().wgsl,
                "fx_brightness_contrast(uv, color, u.params[0].x, u.params[0].y)",
                false,
            ),
            "tint" => (
                ef::tint().wgsl,
                "fx_tint(uv, color, u.params[0].yzw, u.params[1].xyz, u.params[0].x)",
                false,
            ),
            "levels" => (
                ef::levels().wgsl,
                "fx_levels(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, u.params[0].w, u.params[1].x)",
                false,
            ),
            "hue_saturation" => (
                ef::hue_saturation().wgsl,
                "fx_hue_saturation(uv, color, u.params[0].x, u.params[0].y, u.params[0].z)",
                false,
            ),
            "invert" => (
                ef::invert().wgsl,
                "fx_invert(uv, color, u.params[0].x)",
                false,
            ),
            "exposure" => (
                ef::exposure().wgsl,
                "fx_exposure(uv, color, u.params[0].x)",
                false,
            ),
            "vibrance" => (
                ef::vibrance().wgsl,
                "fx_vibrance(uv, color, u.params[0].x)",
                false,
            ),
            "chroma_key" => (
                ef::chroma_key().wgsl,
                "fx_chroma_key(uv, color, u.params[0].xyz, u.params[0].w, u.params[1].x)",
                false,
            ),
            "luma_key" => (
                ef::luma_key().wgsl,
                "fx_luma_key(uv, color, u.params[0].x, u.params[0].y)",
                false,
            ),
            "swap_color" => (
                ef::swap_color().wgsl,
                "fx_swap_color(uv, color, u.params[0].xyz, u.params[1].xyz, u.params[2].x, u.params[2].y)",
                false,
            ),
            "vignette" => (
                ef::vignette().wgsl,
                "fx_vignette(uv, color, u.params[0].x, u.params[0].y)",
                false,
            ),
            "displacement" => (
                ef::displacement_resample().wgsl,
                "fx_displacement_c(uv, color, u.params[0].x, u.params[0].y, vec2<f32>(u.misc.y, u.misc.z))",
                true,
            ),
            "warp" => (
                ef::warp_wave().wgsl,
                "fx_warp_wave_c(uv, color, u.params[0].x, u.params[0].y, vec2<f32>(u.misc.y, u.misc.z))",
                true,
            ),
            "cel_shading" => (
                ef::cel_shade_resample().wgsl,
                "fx_cel_shade(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, u.params[0].w, u.colors[0].rgb, u.params[1].x, u.colors[1].rgb, u.params[1].y, vec2<f32>(u.misc.y, u.misc.z))",
                true,
            ),
            "oil_paint" => (
                ef::oil_paint_resample().wgsl,
                "fx_oil_paint(uv, color, u.params[0].x, u.params[0].y, vec2<f32>(u.misc.y, u.misc.z))",
                true,
            ),
            "match_color" => (
                ef::match_grade_resample().wgsl,
                "fx_match_grade(uv, color, u.params[0].x, u.colors[0].rgb, u.colors[1].rgb, u.colors[2].rgb, u.colors[3].rgb, vec3<f32>(u.params[0].y, u.params[0].z, u.params[0].w), vec3<f32>(u.params[1].x, u.params[1].y, u.params[1].z), 0.0)",
                false,
            ),
            "match_light" => (
                ef::match_grade_resample().wgsl,
                "fx_match_grade(uv, color, u.params[0].x, u.colors[0].rgb, u.colors[1].rgb, u.colors[2].rgb, u.colors[3].rgb, vec3<f32>(u.params[0].y, u.params[0].z, u.params[0].w), vec3<f32>(u.params[1].x, u.params[1].y, u.params[1].z), 1.0)",
                false,
            ),
            "inner_glow" => (
                ef::inner_glow_resample().wgsl,
                "fx_inner_glow(uv, color, u.params[0].x, u.params[0].y, u.colors[0].rgb, u.params[0].z, vec2<f32>(u.misc.y, u.misc.z))",
                true,
            ),
            "inner_shadow" => (
                ef::inner_shadow_resample().wgsl,
                "fx_inner_shadow(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, u.params[0].w, u.params[1].x, u.colors[0].rgb, u.params[1].y, vec2<f32>(u.misc.y, u.misc.z))",
                true,
            ),
            "dither" => (
                ef::dither_filter().wgsl,
                "fx_dither(uv, color, u.params[0].x, u.params[0].y, vec2<f32>(u.misc.y, u.misc.z))",
                true,
            ),
            "rim_light" => (
                ef::rim_light_resample().wgsl,
                "fx_rim_light(uv, color, u.params[0].x, u.params[0].y, u.params[0].z, u.colors[0].rgb, u.params[1].x, u.params[0].w, vec2<f32>(u.misc.y, u.misc.z))",
                true,
            ),
            // NOTE: no "outer_glow" arm on purpose. Outer glow is a
            // blit-stage effect (blurred silhouette under content); a
            // chain twin would double-apply against the blit pass, and the
            // analytic twin cannot reproduce the blur anyway. It previews
            // on CPU (its silhouette blur already takes the GPU compute
            // path inside `blur_buffer`).
            "checkerboard" => (
                ef::checkerboard().wgsl,
                "fx_checkerboard(uv, color, u.params[0].xy, u.params[1].xyz, u.params[2].xyz, 1.0)",
                false,
            ),
            "gradient_ramp" => (
                ef::gradient_ramp().wgsl,
                "fx_gradient_ramp(uv, color, u.params[0].xyz, u.params[1].xyz, u.params[2].x, u.params[2].y)",
                false,
            ),
            _ => {
                return Err(format!("No native WGSL pass implemented for built-in effect {id}"));
            }
        };
        let call = call.replace("vec2<f32>(u.misc.y, u.misc.z)", "fx_content_res()");
        let content_only = matches!(
            id,
            "checkerboard"
                | "gradient_ramp"
                | "vignette"
                | "cel_shading"
                | "oil_paint"
                | "inner_glow"
                | "inner_shadow"
                | "dither"
                | "rim_light"
        );
        Self::compile_resample_mode(
            gpu,
            &format!("FxPass_builtin_{id}"),
            target_format,
            body,
            &call,
            resample,
            content_only,
        )
    }

    /// Twin for one StockOp node in a Node Graph: (kernel body, call
    /// template, floats consumed, needs resample prelude). Every stock
    /// plug-in with a single-pass fragment twin qualifies. Colour slots on
    /// generators/light effects bake in the panel defaults (StockOp nodes
    /// carry float params only).
    fn graph_stock_twin(plugin: StockPlugin) -> Option<(&'static str, String, usize, bool)> {
        let (body, call, resample) = Self::stock_twin(plugin)?;
        // shortcut: graph colour slots are fixed to panel defaults; expose
        // editable colour sockets when graphs gain colour-slot params.
        let mut call = call.to_string();
        for (i, slot) in project::stock::stock_color_slots(plugin).iter().enumerate() {
            let c = project::stock::stock_default_color(plugin, slot);
            call = call.replace(
                &format!("u.colors[{i}].rgb"),
                &format!("vec3<f32>({:.6}, {:.6}, {:.6})", c.r, c.g, c.b),
            );
        }
        let used = Self::params_used(&call);
        Some((body, call, used, resample))
    }

    /// Floats consumed by a call template: highest `u.params[i]` index plus
    /// its component count (a bare `u.params[i]` takes all four).
    fn params_used(call: &str) -> usize {
        let mut used = 0;
        for (at, _) in call.match_indices("u.params[") {
            let rest = &call[at + "u.params[".len()..];
            let Some(end) = rest.find(']') else { continue };
            let Ok(slot) = rest[..end].parse::<usize>() else {
                continue;
            };
            let after = &rest[end + 1..];
            // `.y` needs two floats, not one: take the last component index.
            let comps = if let Some(mask) = after.strip_prefix('.') {
                mask.chars()
                    .take_while(|c| "xyzw".contains(*c))
                    .filter_map(|c| "xyzw".find(c))
                    .max()
                    .map_or(4, |m| m + 1)
            } else {
                4
            };
            used = used.max(slot * 4 + comps);
        }
        used
    }

    /// Shift every `u.params[i]` index in a stock call template forward by
    /// `ofs` vec4 slots (the graph packs each StockOp's floats vec4-aligned).
    fn param_shift(call: &str, ofs: usize) -> String {
        let mut s = call.to_string();
        for i in (0..16).rev() {
            s = s.replace(&format!("u.params[{i}]"), &format!("u.params[{}]", ofs + i));
        }
        s
    }

    /// Scalar view of any wire expression: channel sockets are already
    /// scalars, buses are vec4 — force vec4 first so `.r` is always legal.
    fn scalar_of(expr: &str) -> String {
        format!("(vec4<f32>({expr})).r")
    }

    /// Replace the float slots a wire feeds in a shifted stock call
    /// template (`u.params[slot + k].<c>` → `({expr}).r`). Unwired slots
    /// keep their reference. Run after [`Self::param_shift`] so wire
    /// expressions (which may carry their own `u.params` refs) are never
    /// rescanned.
    fn subst_param_wires(call: &str, slot: usize, wired: &[Option<String>]) -> String {
        let mut out = String::with_capacity(call.len());
        let mut rest = call;
        while let Some(at) = rest.find("u.params[") {
            out.push_str(&rest[..at]);
            let after = &rest[at + "u.params[".len()..];
            let Some(end) = after.find(']') else {
                out.push_str(&rest[at..]);
                return out;
            };
            let Ok(idx) = after[..end].parse::<usize>() else {
                out.push_str(&rest[at..at + "u.params[".len()]);
                rest = after;
                continue;
            };
            let mut consumed = "u.params[".len() + end + 1;
            let mask: String = rest[at + consumed..]
                .strip_prefix('.')
                .map(|m| m.chars().take_while(|c| "xyzw".contains(*c)).collect())
                .unwrap_or_default();
            if !mask.is_empty() {
                consumed += 1 + mask.len();
            }
            let comps: Vec<(char, usize)> = if mask.is_empty() {
                vec![('x', 0), ('y', 1), ('z', 2), ('w', 3)]
            } else {
                mask.chars()
                    .filter_map(|c| "xyzw".find(c).map(|i| (c, i)))
                    .collect()
            };
            let base = idx.saturating_sub(slot) * 4;
            let mut pieces = Vec::with_capacity(comps.len());
            let mut any = false;
            for (c, ci) in comps.iter() {
                match wired.get(base + ci).and_then(|w| w.as_ref()) {
                    Some(expr) => {
                        any = true;
                        pieces.push(FxPass::scalar_of(expr));
                    }
                    None => pieces.push(format!("u.params[{idx}].{c}")),
                }
            }
            if any {
                out.push_str(&match comps.len() {
                    1 => pieces.remove(0),
                    2 => format!("vec2<f32>({})", pieces.join(", ")),
                    3 => format!("vec3<f32>({})", pieces.join(", ")),
                    _ => format!("vec4<f32>({})", pieces.join(", ")),
                });
            } else {
                out.push_str(&rest[at..at + consumed]);
            }
            rest = &rest[at + consumed..];
        }
        out.push_str(rest);
        out
    }

    /// Compile a pass reproducing a color-clean Node Graph exactly: walk
    /// backwards from Output, emit one vec4 WGSL expression per node.
    /// Content (BaseValueIn) is the source pixel, Blend modes are inline
    /// elementwise formulas, StockOp reuses the pointwise kernel twins with
    /// vec4-aligned param slots. Anything else (Math/Lerp/Factor/Break,
    /// spatial kernels, >16 float params, cycles) declines with Err â€” the
    /// caller keeps that graph on the exact CPU path.
    pub fn for_graph(
        gpu: &GpuContext,
        graph: &project::ModifierGraph,
        target_format: wgpu::TextureFormat,
    ) -> Result<Self, String> {
        use project::{ConstantMode, NodeKind};
        let Some(out_id) = graph
            .nodes
            .iter()
            .find(|n| matches!(n.kind, NodeKind::Output))
            .map(|n| n.id.clone())
        else {
            return Err("graph has no Output node".into());
        };
        if !graph.is_color_clean() {
            return Err("graph is not color-clean".into());
        }

        struct Gs<'a> {
            graph: &'a project::ModifierGraph,
            bodies: Vec<&'static str>,
            /// User Wgsl node functions plus one helper per reachable
            /// graph node, emitted before `fx_graph_eval`.
            fns: Vec<String>,
            wgsl_memo: std::collections::HashMap<String, String>,
            wgsl_seq: usize,
            params: Vec<f32>,
            /// Local declarations collected per node helper (stock `var`s,
            /// Transform `tuv`).
            node_decls: std::collections::HashMap<String, String>,
            /// Node id → helper function name.
            memo: std::collections::HashMap<String, String>,
            visiting: Vec<String>,
            node_seq: usize,
            stock_seq: usize,
        }

        impl<'a> Gs<'a> {
            /// Source node/socket wired into `node_id`'s input socket, if any.
            fn wire_conn(&self, node_id: &str, socket: &str) -> Option<(String, String)> {
                self.graph
                    .connections
                    .iter()
                    .find(|c| c.to_node == node_id && c.to_socket == socket)
                    .map(|c| (c.from_node.clone(), c.from_socket.clone()))
            }

            /// Expression for one wire into `node_id`'s socket, if wired.
            fn wire(&mut self, node_id: &str, socket: &str) -> Result<Option<String>, String> {
                match self.wire_conn(node_id, socket) {
                    Some((from, from_socket)) => Ok(Some(self.select_call(
                        &from,
                        &from_socket,
                        "color",
                        "uv",
                    )?)),
                    None => Ok(None),
                }
            }

            /// Scalar parameter expression: a wired socket broadcasts its
            /// red component, an unwired one bakes the literal.
            fn scalar_param(
                &mut self,
                node_id: &str,
                socket: &str,
                default: f32,
            ) -> Result<String, String> {
                Ok(match self.wire(node_id, socket)? {
                    Some(e) => FxPass::scalar_of(&e),
                    None => format!("{default:.9}"),
                })
            }

            /// Expression for one node output socket read at
            /// `(color_expr, uv_expr)`. Clean graphs only wire
            /// `value`/`result`/channel names: a vec4 bus or a `.c`
            /// component read (which broadcasts through WGSL scalar math).
            fn select_call(
                &mut self,
                node_id: &str,
                socket: &str,
                color_expr: &str,
                uv_expr: &str,
            ) -> Result<String, String> {
                // GetLayerFactor's outputs are scalars: splat them into the
                // vec4 bus so `(u.misc.x).a` component reads and bus
                // consumers stay valid WGSL (a bare scalar accessor fails
                // validation and drops the graph to the CPU pixel path).
                if matches!(
                    self.graph.get_node(node_id).map(|n| &n.kind),
                    Some(NodeKind::GetLayerFactor)
                ) {
                    return Ok(match socket {
                        "invert" => "vec4<f32>(1.0 - u.misc.x)".to_string(),
                        _ => "vec4<f32>(u.misc.x)".to_string(),
                    });
                }
                let bus = if self.graph.get_node(node_id).is_none() {
                    color_expr.to_string()
                } else {
                    let name = self.node_fn(node_id)?;
                    format!("{name}({color_expr}, {uv_expr})")
                };
                Ok(match socket {
                    "value" | "result" | "" => bus,
                    "r" | "x" => format!("({bus}).r"),
                    "g" | "y" => format!("({bus}).g"),
                    "b" | "z" => format!("({bus}).z"),
                    _ => format!("({bus}).a"),
                })
            }

            /// Emit one helper `fn fx_node_N(color, uv) -> vec4` per
            /// reachable node (dependencies first) and return its name.
            fn node_fn(&mut self, node_id: &str) -> Result<String, String> {
                if let Some(name) = self.memo.get(node_id) {
                    return Ok(name.clone());
                }
                if self.visiting.iter().any(|v| v == node_id) {
                    return Err("cycle in color-clean graph".into());
                }
                self.visiting.push(node_id.to_string());
                let node = match self.graph.get_node(node_id) {
                    Some(n) => n.kind.clone(),
                    None => {
                        self.visiting.pop();
                        return Err(format!("missing graph node: {node_id}"));
                    }
                };
                let res = self.node_kind(node_id, &node);
                self.visiting.pop();
                let expr = res?;
                let name = format!("fx_node_{}", self.node_seq);
                self.node_seq += 1;
                let decls = self.node_decls.remove(node_id).unwrap_or_default();
                self.fns.push(format!(
                    "fn {name}(color: vec4<f32>, uv: vec2<f32>) -> vec4<f32> {{\n{decls}    return {expr};\n}}\n"
                ));
                self.memo.insert(node_id.to_string(), name.clone());
                Ok(name)
            }

            fn node_kind(
                &mut self,
                node_id: &str,
                kind: &project::NodeKind,
            ) -> Result<String, String> {
                use project::modifier::{GraphBlendMode, MathOp, WaveType};
                Ok(match kind {
                    NodeKind::BaseValueIn => "color".to_string(),
                    NodeKind::Constant {
                        mode,
                        value,
                        g,
                        b,
                        a,
                    } => {
                        // Mirror of the engine's constant_comp expansion.
                        let src = [*value, *g, *b, *a];
                        let v: [f32; 4] = match mode {
                            ConstantMode::Float | ConstantMode::Int => [src[0]; 4],
                            ConstantMode::Color => src,
                            ConstantMode::Vec2 => [src[0], src[1], 0.0, 1.0],
                            ConstantMode::Vec3 => [src[0], src[1], src[2], 1.0],
                        };
                        format!(
                            "vec4<f32>({:.9}, {:.9}, {:.9}, {:.9})",
                            v[0], v[1], v[2], v[3]
                        )
                    }
                    NodeKind::Blend { mode, default_b } => {
                        // a + (mode.mix(a,b) - a) * w — the CPU per-channel
                        // walk folds to elementwise vector math here.
                        let a = self
                            .wire(node_id, "a")?
                            .unwrap_or_else(|| "vec4<f32>(0.0)".to_string());
                        let b = self
                            .wire(node_id, "b")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", default_b));
                        let w = self
                            .wire(node_id, "weight")?
                            .unwrap_or_else(|| "u.misc.x".to_string());
                        let mix = match mode {
                            GraphBlendMode::Linear => b.clone(),
                            GraphBlendMode::Screen => {
                                format!("(1.0 - (1.0 - {a}) * (1.0 - {b}))")
                            }
                            GraphBlendMode::Multiply => format!("({a} * {b})"),
                            GraphBlendMode::Add => format!("({a} + {b})"),
                            GraphBlendMode::Subtract => format!("({a} - {b})"),
                            GraphBlendMode::Difference => format!("(abs({a} - {b}))"),
                            GraphBlendMode::Overlay => format!(
                                "(select(1.0 - 2.0 * (1.0 - {a}) * (1.0 - {b}), 2.0 * {a} * {b}, {a} < vec4<f32>(0.5)))"
                            ),
                        };
                        format!("(({a}) + ({mix} - ({a})) * ({w}))")
                    }
                    NodeKind::StockOp { plugin, params } => {
                        let Some((body, call, used, resample)) = FxPass::graph_stock_twin(*plugin)
                        else {
                            return Err(format!("no graph WGSL twin for {:?}", plugin));
                        };
                        let helper = crate::effect_filters::FX_RESAMPLE_WGSL;
                        if resample && !self.bodies.contains(&helper) {
                            self.bodies.push(helper);
                        }
                        if !self.bodies.contains(&body) {
                            self.bodies.push(body);
                        }
                        // Vec4-aligned param slots, resolved against the
                        // descriptor defaults exactly like the CPU.
                        let resolved = project::stock::stock_params_resolved(*plugin, params);
                        let slot = self.params.len().div_ceil(4);
                        self.params
                            .extend_from_slice(&resolved[..used.min(resolved.len())]);
                        while !self.params.len().is_multiple_of(4) {
                            self.params.push(0.0);
                        }
                        let var = format!("s{}", self.stock_seq);
                        self.stock_seq += 1;
                        let input = self
                            .wire(node_id, "in")?
                            .unwrap_or_else(|| "vec4<f32>(0.0)".to_string());
                        self.node_decls
                            .entry(node_id.to_string())
                            .or_default()
                            .push_str(&format!("    var {var} = {input};\n"));
                        // Wired parameter sockets override their slot.
                        let mut wired: Vec<Option<String>> = Vec::with_capacity(used);
                        for i in 0..used {
                            wired.push(self.wire(node_id, &format!("p{i}"))?);
                        }
                        let shifted = FxPass::param_shift(&call, slot);
                        FxPass::subst_param_wires(&shifted, slot, &wired)
                            .replace("(uv, color,", &format!("(uv, {var},"))
                            .replace("RES", "fx_content_res()")
                    }
                    NodeKind::Output => self
                        .wire(node_id, "result")?
                        .unwrap_or_else(|| "vec4<f32>(0.0)".to_string()),
                    NodeKind::Wgsl { code } => {
                        if code.trim().is_empty() {
                            return Err("Wgsl node has no code".into());
                        }
                        // One user fn per unique code; their bodies must
                        // `return vec4<f32>(...)` (WGSL).
                        let name = match self.wgsl_memo.get(code) {
                            Some(n) => n.clone(),
                            None => {
                                let n = format!("wgsl_user_fn_{}", self.wgsl_seq);
                                self.wgsl_seq += 1;
                                self.wgsl_memo.insert(code.clone(), n.clone());
                                self.fns.push(format!(
                                    "fn {n}(color: vec4<f32>, uv: vec2<f32>, p: vec4<f32>) -> vec4<f32> {{\n{}\n}}\n",
                                    code
                                ));
                                n
                            }
                        };
                        let scalar_wire =
                            |g: &mut Self, sock: &str| -> Result<Option<String>, String> {
                                Ok(g.wire(node_id, sock)?.map(|e| FxPass::scalar_of(&e)))
                            };
                        let c = self
                            .wire(node_id, "color")?
                            .unwrap_or_else(|| "vec4<f32>(0.0)".to_string());
                        let p0 = scalar_wire(self, "p0")?.unwrap_or_else(|| "0.0".to_string());
                        let p1 = scalar_wire(self, "p1")?.unwrap_or_else(|| "0.0".to_string());
                        let p2 = scalar_wire(self, "p2")?.unwrap_or_else(|| "0.0".to_string());
                        let p3 = scalar_wire(self, "p3")?.unwrap_or_else(|| "0.0".to_string());
                        format!(
                            "{}({c}, uv, vec4<f32>({}, {}, {}, {}))",
                            name, p0, p1, p2, p3
                        )
                    }
                    NodeKind::Transform {
                        x,
                        y,
                        scale,
                        rotation,
                    } => {
                        let sx = self.scalar_param(node_id, "x", *x)?;
                        let sy = self.scalar_param(node_id, "y", *y)?;
                        let ss = self.scalar_param(node_id, "scale", *scale)?;
                        let sr = self.scalar_param(node_id, "rotation", *rotation)?;
                        // CPU guards a zero scale to 1.0.
                        let sc = format!("select(({ss}), 1.0, abs(({ss})) < 1e-6)");
                        let tuv = format!(
                            "(mat2x2<f32>(cos(({sr})), sin(({sr})), -sin(({sr})), cos(({sr}))) * ((uv - vec2<f32>(0.5)) / vec2<f32>({sc})) + vec2<f32>(0.5) - vec2<f32>(({sx}), ({sy})))"
                        );
                        self.node_decls
                            .entry(node_id.to_string())
                            .or_default()
                            .push_str(&format!("    let tuv = {tuv};\n"));
                        let tcol = "textureSample(src_tex, src_sampler, tuv)";
                        // A wired input is re-evaluated at the transformed
                        // UV; unwired keeps the source-image default.
                        match self.wire_conn(node_id, "color") {
                            Some((from, from_socket)) => {
                                self.select_call(&from, &from_socket, tcol, "tuv")?
                            }
                            None => tcol.to_string(),
                        }
                    }
                    NodeKind::Tile { repeat_x, repeat_y } => {
                        let rx = self.scalar_param(node_id, "repeat_x", *repeat_x)?;
                        let ry = self.scalar_param(node_id, "repeat_y", *repeat_y)?;
                        format!(
                            "textureSample(src_tex, src_sampler, fract(uv * vec2<f32>(({rx}), ({ry}))))"
                        )
                    }
                    NodeKind::Glow { radius, intensity } => {
                        if !self.bodies.contains(&FX_RING_WGSL) {
                            self.bodies.push(FX_RING_WGSL);
                        }
                        let c = self
                            .wire(node_id, "color")?
                            .unwrap_or_else(|| "vec4<f32>(0.0)".to_string());
                        let r = self.scalar_param(node_id, "radius", *radius)?;
                        let i = self.scalar_param(node_id, "intensity", *intensity)?;
                        format!("(({c}) + fx_ring(uv, ({r})) * {i})")
                    }
                    NodeKind::Bloom {
                        threshold,
                        radius,
                        intensity,
                    } => {
                        if !self.bodies.contains(&FX_BRIGHT_RING_WGSL) {
                            self.bodies.push(FX_BRIGHT_RING_WGSL);
                        }
                        let c = self
                            .wire(node_id, "color")?
                            .unwrap_or_else(|| "vec4<f32>(0.0)".to_string());
                        let th = self.scalar_param(node_id, "threshold", *threshold)?;
                        let r = self.scalar_param(node_id, "radius", *radius)?;
                        let i = self.scalar_param(node_id, "intensity", *intensity)?;
                        format!("(({c}) + fx_bright_ring(uv, ({r}), {th}) * {i})")
                    }
                    NodeKind::Math { op, default_b } => {
                        let a = self
                            .wire(node_id, "a")?
                            .unwrap_or_else(|| "color".to_string());
                        let b = self
                            .wire(node_id, "b")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", default_b));
                        match op {
                            MathOp::Add => format!("({a} + {b})"),
                            MathOp::Subtract => format!("({a} - {b})"),
                            MathOp::Multiply => format!("({a} * {b})"),
                            // CPU guard: |b| < 1e-6 passes `a` through.
                            MathOp::Divide => format!(
                                "(select({a} / vec4<f32>({b}), {a}, abs(vec4<f32>({b})) < vec4<f32>(1e-6)))"
                            ),
                            MathOp::Power => format!("(pow({a}, vec4<f32>({b})))"),
                            // B is unused: sqrt is unary; negative inputs clamp to 0.
                            MathOp::Sqrt => {
                                format!("(sqrt(max(vec4<f32>({a}), vec4<f32>(0.0))))")
                            }
                            MathOp::Quantize => format!(
                                "(select(vec4<f32>({a}), (round(({a}) / ({b}))) * ({b}), abs(vec4<f32>({b})) >= vec4<f32>(1e-6)))"
                            ),
                            MathOp::Modulo => format!(
                                "(select(vec4<f32>({a}), ({a}) - floor(({a}) / ({b})) * ({b}), abs(vec4<f32>({b})) >= vec4<f32>(1e-6)))"
                            ),
                            MathOp::DotProduct => {
                                format!("(vec4<f32>(dot(vec3<f32>(({a}).xyz), vec3<f32>(({b}).xyz))))")
                            }
                            MathOp::LessThan => {
                                format!("(select(vec4<f32>(0.0), vec4<f32>(1.0), ({a}) < ({b})))")
                            }
                            MathOp::GreaterThan => {
                                format!("(select(vec4<f32>(0.0), vec4<f32>(1.0), ({a}) > ({b})))")
                            }
                            MathOp::Equal => format!(
                                "(select(vec4<f32>(0.0), vec4<f32>(1.0), abs(({a}) - ({b})) < vec4<f32>(1e-6)))"
                            ),
                        }
                    }
                    NodeKind::Lerp {
                        default_a,
                        default_b,
                    } => {
                        let a = self
                            .wire(node_id, "a")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", default_a));
                        let b = self
                            .wire(node_id, "b")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", default_b));
                        let w = self
                            .wire(node_id, "weight")?
                            .unwrap_or_else(|| "u.misc.x".to_string());
                        format!("(({a}) + (({b}) - ({a})) * ({w}))")
                    }
                    NodeKind::Clamp { min, max } => {
                        let v = self
                            .wire(node_id, "val")?
                            .unwrap_or_else(|| "color".to_string());
                        let mn = self
                            .wire(node_id, "min")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", min));
                        let mx = self
                            .wire(node_id, "max")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", max));
                        format!("(clamp(({v}), min(({mn}), ({mx})), max(({mn}), ({mx}))))")
                    }
                    NodeKind::Remap {
                        in_min,
                        in_max,
                        out_min,
                        out_max,
                    } => {
                        let v = self
                            .wire(node_id, "val")?
                            .unwrap_or_else(|| "u.misc.x".to_string());
                        let imin = self
                            .wire(node_id, "in_min")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", in_min));
                        let imax = self
                            .wire(node_id, "in_max")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", in_max));
                        let omin = self
                            .wire(node_id, "out_min")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", out_min));
                        let omax = self
                            .wire(node_id, "out_max")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", out_max));
                        format!(
                            "(({omin}) + clamp((({v}) - ({imin})) / max(abs(({imax}) - ({imin})), vec4<f32>(1e-6)), vec4<f32>(0.0), vec4<f32>(1.0)) * (({omax}) - ({omin})))"
                        )
                    }
                    NodeKind::Smoothstep { edge0, edge1 } => {
                        let v = self
                            .wire(node_id, "val")?
                            .unwrap_or_else(|| "u.misc.x".to_string());
                        let e0 = self
                            .wire(node_id, "edge0")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", edge0));
                        let e1 = self
                            .wire(node_id, "edge1")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", edge1));
                        let t = format!(
                            "clamp((({v}) - ({e0})) / max(abs(({e1}) - ({e0})), vec4<f32>(1e-6)), vec4<f32>(0.0), vec4<f32>(1.0))"
                        );
                        format!("(({t}) * ({t}) * (3.0 - 2.0 * ({t})))")
                    }
                    NodeKind::FloatCurve {
                        points,
                        factor,
                        value,
                    } => {
                        // PCHIP per channel; tangents are baked in Rust so the
                        // WGSL twin matches `project::modifier::eval_float_curve`.
                        let v = self
                            .wire(node_id, "value")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", value));
                        let f = self
                            .wire(node_id, "factor")?
                            .unwrap_or_else(|| format!("vec4<f32>({:.9})", factor));
                        let n = points.len();
                        if n < 2 {
                            if n == 1 {
                                let y = format!("vec4<f32>({:.9})", points[0][1].clamp(0.0, 1.0));
                                return Ok(format!("(({v}) + (({y}) - ({v})) * ({f}))"));
                            }
                            return Ok(format!("({v})"));
                        }
                        let tangents = project::modifier::float_curve_tangents(points);
                        let nums = |vals: &[f32]| {
                            vals.iter()
                                .map(|x| format!("{x:.9}"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        };
                        let xs: Vec<f32> = points.iter().map(|p| p[0]).collect();
                        let ys: Vec<f32> = points.iter().map(|p| p[1]).collect();
                        let id = self.stock_seq;
                        self.stock_seq += 1;
                        self.fns.push(format!(
                            "fn fx_fc_{id}_s(x: f32) -> f32 {{\n    let xs = array<f32, {n}>({});\n    let ys = array<f32, {n}>({});\n    let ms = array<f32, {n}>({});\n    let xc = clamp(x, 0.0, 1.0);\n    var y = ys[0u];\n    for (var i: u32 = 0u; i < {}u; i = i + 1u) {{\n        if (xc >= xs[i] && xc <= xs[i + 1u]) {{\n            let h = max(xs[i + 1u] - xs[i], 1e-5);\n            let t = clamp((xc - xs[i]) / h, 0.0, 1.0);\n            let t2 = t * t;\n            let t3 = t2 * t;\n            y = (2.0 * t3 - 3.0 * t2 + 1.0) * ys[i]\n                + (t3 - 2.0 * t2 + t) * h * ms[i]\n                + (-2.0 * t3 + 3.0 * t2) * ys[i + 1u]\n                + (t3 - t2) * h * ms[i + 1u];\n        }}\n    }}\n    return clamp(y, 0.0, 1.0);\n}}\nfn fx_fc_{id}(x: vec4<f32>) -> vec4<f32> {{\n    return vec4<f32>(fx_fc_{id}_s(x.x), fx_fc_{id}_s(x.y), fx_fc_{id}_s(x.z), fx_fc_{id}_s(x.w));\n}}\n",
                            nums(&xs), nums(&ys), nums(&tangents), n - 1
                        ));
                        format!("(({v}) + (fx_fc_{id}({v}) - ({v})) * ({f}))")
                    }
                    NodeKind::Noise {
                        frequency,
                        amplitude,
                    } => {
                        if !self.bodies.contains(&FX_NOISE_WGSL) {
                            self.bodies.push(FX_NOISE_WGSL);
                        }
                        let f = self
                            .wire(node_id, "factor")?
                            .unwrap_or_else(|| "u.misc.x".to_string());
                        let freq = self
                            .wire(node_id, "freq")?
                            .unwrap_or_else(|| format!("{:.9}", frequency));
                        let amp = self
                            .wire(node_id, "amp")?
                            .unwrap_or_else(|| format!("{:.9}", amplitude));
                        format!("fx_noise(vec4<f32>({f}), vec4<f32>({freq}), vec4<f32>({amp}))")
                    }
                    NodeKind::Wave {
                        wave_type,
                        frequency,
                        amplitude,
                        offset,
                    } => {
                        let f = self
                            .wire(node_id, "factor")?
                            .unwrap_or_else(|| "u.misc.x".to_string());
                        let freq = self
                            .wire(node_id, "freq")?
                            .unwrap_or_else(|| format!("{:.9}", frequency));
                        let amp = self
                            .wire(node_id, "amp")?
                            .unwrap_or_else(|| format!("{:.9}", amplitude));
                        let phase =
                            format!("vec4<f32>({f}) * vec4<f32>({freq}) + vec4<f32>({offset:.9})");
                        match wave_type {
                            WaveType::Sine => format!(
                                "(sin(({phase}) * vec4<f32>(6.283185307)) * vec4<f32>({amp}))"
                            ),
                            WaveType::Triangle => {
                                let t = format!("fract({phase})");
                                format!(
                                    "(select((({t}) * 4.0 - 1.0), (3.0 - ({t}) * 4.0), ({t}) < vec4<f32>(0.5)) * vec4<f32>({amp}))"
                                )
                            }
                            WaveType::Square => format!(
                                "(select(vec4<f32>(-1.0), vec4<f32>(1.0), fract({phase}) < vec4<f32>(0.5)) * vec4<f32>({amp}))"
                            ),
                        }
                    }
                    NodeKind::Stepped { steps } => {
                        let v = self
                            .wire(node_id, "val")?
                            .unwrap_or_else(|| "u.misc.x".to_string());
                        let s = self
                            .wire(node_id, "steps")?
                            .unwrap_or_else(|| format!("{:.9}", steps));
                        format!(
                            "((floor(vec4<f32>({v}) * max(vec4<f32>({s}), vec4<f32>(1.0)))) / max(vec4<f32>({s}), vec4<f32>(1.0)))"
                        )
                    }
                    NodeKind::MakeVector { .. } | NodeKind::MakeColor => {
                        // Per-channel gather; each slot reads its matching
                        // component of the wired bus, unwired slots echo the
                        // base color component (CPU comp pass-through).
                        let slot = |wire: Option<String>, comp: &str| {
                            wire.map_or_else(
                                || format!("(color).{comp}"),
                                |e| format!("(vec4<f32>({e})).{comp}"),
                            )
                        };
                        let r = slot(self.wire(node_id, "x")?.or(self.wire(node_id, "r")?), "r");
                        let g = slot(self.wire(node_id, "y")?.or(self.wire(node_id, "g")?), "g");
                        let b = slot(self.wire(node_id, "z")?.or(self.wire(node_id, "b")?), "b");
                        let a = slot(self.wire(node_id, "a")?.or(self.wire(node_id, "w")?), "a");
                        format!("vec4<f32>({r}, {g}, {b}, {a})")
                    }
                    NodeKind::BreakVector { .. } | NodeKind::BreakColor => {
                        // Per-component fan-out; scalar sources splat through
                        // the vec4 constructor, exactly the CPU replication.
                        let bus = self
                            .wire(node_id, "in")?
                            .unwrap_or_else(|| "color".to_string());
                        format!("vec4<f32>({bus})")
                    }
                    NodeKind::GetLayerFactor => "vec4<f32>(u.misc.x)".to_string(),
                    _ => return Err(format!("graph node not twinable: {:?}", kind)),
                })
            }
        }

        let mut gs = Gs {
            graph,
            bodies: Vec::new(),
            fns: Vec::new(),
            wgsl_memo: std::collections::HashMap::new(),
            wgsl_seq: 0,
            params: Vec::new(),
            node_decls: std::collections::HashMap::new(),
            memo: std::collections::HashMap::new(),
            visiting: Vec::new(),
            node_seq: 0,
            stock_seq: 0,
        };
        // Output's helper pulls in every reachable node helper first.
        let out_fn = gs.node_fn(&out_id)?;
        // FxUniforms packs 16 float params (4x vec4); anything wider
        // declines to the CPU path.
        if gs.params.len() > 64 {
            return Err(format!(
                "graph params need {} floats > 64 budget",
                gs.params.len()
            ));
        }
        let mut body = String::new();
        for b in &gs.bodies {
            body.push_str(b);
            body.push('\n');
        }
        for f in &gs.fns {
            body.push_str(f);
        }
        body.push_str(&format!(
            "fn fx_graph_eval(color: vec4<f32>, uv: vec2<f32>) -> vec4<f32> {{\n    return {out_fn}(color, uv);\n}}\n"
        ));
        let mut pass = Self::compile(
            gpu,
            "FxPass_graph",
            target_format,
            &body,
            "fx_graph_eval(color, uv)",
            &[],
        )?;
        pass.graph_params = gs.params;
        Ok(pass)
    }
    fn compile(
        gpu: &GpuContext,
        label: &str,
        target_format: wgpu::TextureFormat,
        body: &str,
        call: &str,
        uv_calls: &[&str],
    ) -> Result<Self, String> {
        let fragment_src = fx_fragment_src(body, uv_calls, call);
        let full_src = format!("{FX_VERT}\n{fragment_src}");
        Self::new(gpu, target_format, label, &full_src)
    }

    /// Compile with the bilinear-exact resampling helper prepended when
    /// `resample` is set (sampling twins need it; point twins omit it).
    fn compile_resample(
        gpu: &GpuContext,
        label: &str,
        target_format: wgpu::TextureFormat,
        body: &str,
        call: &str,
        resample: bool,
    ) -> Result<Self, String> {
        Self::compile_resample_mode(gpu, label, target_format, body, call, resample, false)
    }

    fn compile_resample_mode(
        gpu: &GpuContext,
        label: &str,
        target_format: wgpu::TextureFormat,
        body: &str,
        call: &str,
        resample: bool,
        content_only: bool,
    ) -> Result<Self, String> {
        let owned;
        let body = if resample {
            owned = format!("{}\n{body}", crate::effect_filters::FX_RESAMPLE_WGSL);
            &owned
        } else {
            body
        };
        let fragment_src = fx_fragment_src_mode(body, &[], call, content_only);
        let full_src = format!("{FX_VERT}\n{fragment_src}");
        Self::new(gpu, target_format, label, &full_src)
    }

    /// Record the pass into `encoder`: `source_view` -> `target` with packed uniforms.
    pub fn record_into(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        source_view: &wgpu::TextureView,
        target: &RenderTarget,
        uniforms: FxUniforms,
    ) {
        let uniform_buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Fx Uniform Buffer"),
            size: std::mem::size_of::<FxUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue
            .write_buffer(&uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
        let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Fx Bind Group"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform_buffer.as_entire_binding(),
                },
            ],
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Fx Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.view(),
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Run the pass: `source_view` -> `target` with packed uniforms.
    pub fn render(
        &self,
        gpu: &GpuContext,
        source_view: &wgpu::TextureView,
        target: &RenderTarget,
        uniforms: FxUniforms,
    ) {
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Fx Command Encoder"),
            });
        self.record_into(gpu, &mut encoder, source_view, target, uniforms);
        gpu.queue.submit(std::iter::once(encoder.finish()));
    }

    /// Identity blit: copies one target into another inside a multi-stage
    /// chain (landing a merge result back in the chain cursor).
    pub fn blit(gpu: &GpuContext, target_format: wgpu::TextureFormat) -> Result<Self, String> {
        const BODY: &str = r#"fn fx_blit(uv: vec2<f32>, color: vec4<f32>) -> vec4<f32> {
    return color;
}"#;
        Self::compile(
            gpu,
            "FxPass_blit",
            target_format,
            BODY,
            "fx_blit(uv, color)",
            &[],
        )
    }

    /// Bright-pass extract shared by the spatial bloom stage: pixels whose
    /// premultiplied luminance clears 0.45 pass through, everything else
    /// goes transparent (mirrors `apply_bloom`).
    pub fn bright_extract(
        gpu: &GpuContext,
        target_format: wgpu::TextureFormat,
    ) -> Result<Self, String> {
        const BODY: &str = r#"fn fx_bright_extract(uv: vec2<f32>, color: vec4<f32>) -> vec4<f32> {
    let lum = dot(color.rgb, vec3<f32>(0.299, 0.587, 0.114)) * color.a;
    if (lum > 0.45) {
        return color;
    }
    return vec4<f32>(0.0);
}"#;
        Self::compile(
            gpu,
            "FxPass_bright_extract",
            target_format,
            BODY,
            "fx_bright_extract(uv, color)",
            &[],
        )
    }

    /// Long-shadow march stage for the multi-stage stock Long Shadow path:
    /// extrusion mask with fade + tint (see `effect_filters::
    /// stock_long_shadow_march`). Params/colors travel in the shared
    /// uniforms; needs the resampling helper for the mask taps.
    pub fn shadow_march(
        gpu: &GpuContext,
        target_format: wgpu::TextureFormat,
    ) -> Result<Self, String> {
        Self::compile_resample(
            gpu,
            "FxPass_shadow_march",
            target_format,
            crate::effect_filters::stock_long_shadow_march().wgsl,
            "fx_stock_long_shadow_march(uv, color, fx_content_res())",
            true,
        )
    }

    /// Outer-glow aura fill for the multi-stage built-in aura path:
    /// spread-boosted PURE-ALPHA silhouette (black rgb like the CPU
    /// `sil` buffer), feeding the shared compute blur; the under-merge
    /// applies the authored tint at composite time (exactly the CPU
    /// blur-then-colorize order â€” colorizing after the sigma blur).
    pub fn glow_fill(gpu: &GpuContext, target_format: wgpu::TextureFormat) -> Result<Self, String> {
        const BODY: &str = r#"fn fx_outer_glow_fill(uv: vec2<f32>, color: vec4<f32>) -> vec4<f32> {
    let boost = select(1.0, 1.0 + u.params[0].x / 20.0, u.params[0].x > 5.0);
    let a = min(color.a * boost, 1.0) * clamp(u.params[0].y, 0.0, 1.0);
    if (a <= 0.002) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(0.0, 0.0, 0.0, a);
}"#;
        Self::compile(
            gpu,
            "FxPass_glow_fill",
            target_format,
            BODY,
            "fx_outer_glow_fill(uv, color)",
            &[],
        )
    }

    /// Drop-shadow aura fill: pure-alpha silhouette sampled at the shadow
    /// offset via the resample helper (offset in px â€” blur commutes with
    /// the constant offset, so sampling before blurring matches the CPU
    /// order). The under-merge applies the tint.
    pub fn shadow_fill(
        gpu: &GpuContext,
        target_format: wgpu::TextureFormat,
    ) -> Result<Self, String> {
        const BODY: &str = r#"fn fx_drop_shadow_fill(uv: vec2<f32>, color: vec4<f32>, res: vec2<f32>) -> vec4<f32> {
    let px = uv * res - vec2<f32>(0.5);
    let s = fx_sample_cpu(px - vec2<f32>(u.params[0].x, u.params[0].y), res);
    let a = s.a * clamp(u.params[0].z, 0.0, 1.0);
    if (a <= 0.002) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(0.0, 0.0, 0.0, a);
}"#;
        Self::compile_resample(
            gpu,
            "FxPass_shadow_fill",
            target_format,
            BODY,
            "fx_drop_shadow_fill(uv, color, fx_content_res())",
            true,
        )
    }
}

/// Two-texture merge pass: binary fullscreen ops (unsharp mix, screen)
/// that need the original AND a derived buffer side by side. Same
/// fullscreen triangle + `FxUniforms` block as [`FxPass`]; bindings are
/// `tex_a(0)`, `tex_b(1)`, sampler(2), uniforms(3).
pub struct FxMergePass {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl FxMergePass {
    /// Build from a transparency gate plus the merge expression assigning
    /// the output color (`o` is the primary sample, `b` the secondary).
    fn from_calls(
        gpu: &GpuContext,
        target_format: wgpu::TextureFormat,
        label: &str,
        gate: &str,
        merge_call: &str,
    ) -> Result<Self, String> {
        const BINDINGS: &str = r#"
struct FxUniforms {
    params: array<vec4<f32>, 16>,
    colors: array<vec4<f32>, 4>,
    misc: vec4<f32>,
};

@group(0) @binding(0) var tex_a: texture_2d<f32>;
@group(0) @binding(1) var tex_b: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var<uniform> u: FxUniforms;
"#;
        let src = format!(
            "{FX_VERT}\n{BINDINGS}\n@fragment\nfn fs_main(in: VsOut) -> @location(0) vec4<f32> {{\n    let o = textureSample(tex_a, samp, in.uv);\n    let b = textureSample(tex_b, samp, in.uv);\n    if ({gate}) {{\n        return o;\n    }}\n    return {merge_call};\n}}\n"
        );
        naga::front::wgsl::parse_str(&src)
            .map_err(|e| format!("fx merge pass {label} WGSL invalid: {e:?}"))?;
        let shader = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            });
        let bind_group_layout =
            gpu.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some(label),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 2,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 3,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                    ],
                });
        let pipeline_layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[&bind_group_layout],
                push_constant_ranges: &[],
            });
        let pipeline = gpu
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target_format,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    unclipped_depth: false,
                    conservative: false,
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            });
        let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some(label),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        Ok(Self {
            pipeline,
            bind_group_layout,
            sampler,
        })
    }

    /// Unsharp-mask merge: `orig + (orig - blurred) * k`, alpha preserved
    /// (mirrors `apply_sharpen`).
    pub fn unsharp(gpu: &GpuContext, target_format: wgpu::TextureFormat) -> Result<Self, String> {
        Self::from_calls(
            gpu,
            target_format,
            "FxMerge_unsharp",
            "o.a <= 0.0",
            "vec4<f32>(clamp(o.rgb + (o.rgb - b.rgb) * u.params[0].x, vec3<f32>(0.0), vec3<f32>(1.0)), o.a)",
        )
    }

    /// Screen merge for the bloom stage: `1 - (1-o)(1-g*k)` with the glow
    /// alpha gate (mirrors `apply_bloom`).
    pub fn screen(gpu: &GpuContext, target_format: wgpu::TextureFormat) -> Result<Self, String> {
        Self::from_calls(
            gpu,
            target_format,
            "FxMerge_screen",
            "o.a <= 0.0 || b.a <= 0.0",
            "vec4<f32>(clamp(vec3<f32>(1.0) - (vec3<f32>(1.0) - o.rgb) * (vec3<f32>(1.0) - b.rgb * u.params[0].x), vec3<f32>(0.0), vec3<f32>(1.0)), o.a)",
        )
    }

    /// Long-shadow under-merge: source over the blurred shadow layer
    /// (`u.params[0].x` = mode 0 behind / 1 cutout / 2 only). The shadow
    /// layer holds straight bytes (tint, alpha â€” exactly the CPU
    /// `to_rgba8` feed), so the composite re-premultiplies explicitly â€”
    /// mirroring `k_long_shadow`'s odd-but-exact `d + s * (1 - s.a)` form
    /// rather than "fixing" it.
    pub fn shadow_under(
        gpu: &GpuContext,
        target_format: wgpu::TextureFormat,
    ) -> Result<Self, String> {
        // Gate skips only for behind/cutout (shadow-only must emit the
        // shadow layer untouched, including its transparent pixels).
        Self::from_calls(
            gpu,
            target_format,
            "FxMerge_shadow_under",
            "b.a <= 0.0 && u.params[0].x < 1.5",
            "select(select(vec4<f32>((o.rgb * o.a + b.rgb * b.a * (1.0 - b.a)) / max(o.a + b.a * (1.0 - o.a), 0.000001), o.a + b.a * (1.0 - o.a)), b, u.params[0].x >= 1.5), o, u.params[0].x >= 0.5 && u.params[0].x < 1.5 && o.a > 0.01)",
        )
    }

    /// Aura under-merge: content over the blurred aura silhouette. The
    /// aura holds pure-alpha bytes (black rgb â€” the CPU `sil` blur
    /// feed), so this colorizes with `u.colors[0]` AT composite time,
    /// mirroring the CPU colorize-after-blur order; bytes land normalized
    /// back to straight alpha for the chain cursor.
    pub fn under_prem(
        gpu: &GpuContext,
        target_format: wgpu::TextureFormat,
    ) -> Result<Self, String> {
        // Gates: no aura (pure content passthrough) and full content
        // coverage (aura fully occluded â€” mirrors src-over's 1 - o.a â‰ˆ 0).
        Self::from_calls(
            gpu,
            target_format,
            "FxMerge_under_prem",
            "b.a <= 0.0 || o.a >= 0.999",
            "vec4<f32>((o.rgb * o.a + u.colors[0].rgb * b.a * (1.0 - o.a)) / max(o.a + b.a * (1.0 - o.a), 0.000001), o.a + b.a * (1.0 - o.a))",
        )
    }

    /// Record the merge into `encoder`: `(view_a, view_b)` -> `target`.
    pub fn record_into(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        view_a: &wgpu::TextureView,
        view_b: &wgpu::TextureView,
        target: &RenderTarget,
        uniforms: FxUniforms,
    ) {
        let uniform_buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Fx Merge Uniform Buffer"),
            size: std::mem::size_of::<FxUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue
            .write_buffer(&uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
        let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Fx Merge Bind Group"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view_a),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view_b),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: uniform_buffer.as_entire_binding(),
                },
            ],
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Fx Merge Render Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.view(),
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

/// Built-in (non-stock) evaluated effects whose WGSL twin reproduces the
/// CPU kernel within u8 rounding (gentle point math, no time seeds, no
/// spatial resampling): the set the live GPU chain may take without
/// visual change. Same audit bar as [`CHAIN_SAFE_STOCK`].
pub const CHAIN_SAFE_BUILTIN: [&str; 21] = [
    "brightness_contrast",
    "tint",
    "levels",
    "hue_saturation",
    "invert",
    "exposure",
    "vibrance",
    "chroma_key",
    "luma_key",
    "swap_color",
    "vignette",
    "displacement",
    "warp",
    "oil_paint",
    "checkerboard",
    "gradient_ramp",
    "match_color",
    "match_light",
    "inner_glow",
    "inner_shadow",
    "rim_light",
];

/// Stable built-in id for a GPU-ported evaluated effect, if any.
pub fn builtin_gpu_id(effect: &compositor::EvaluatedEffectType) -> Option<&'static str> {
    use compositor::EvaluatedEffectType as E;
    match effect {
        E::BrightnessContrast { .. } => Some("brightness_contrast"),
        E::Tint { .. } => Some("tint"),
        E::Levels { .. } => Some("levels"),
        E::HueSaturation { .. } => Some("hue_saturation"),
        E::Invert { .. } => Some("invert"),
        E::Exposure { .. } => Some("exposure"),
        E::Vibrance { .. } => Some("vibrance"),
        E::ChromaKey { .. } => Some("chroma_key"),
        E::LumaKey { .. } => Some("luma_key"),
        E::SwapColor { .. } => Some("swap_color"),
        E::Vignette { .. } => Some("vignette"),
        E::DisplacementMap { .. } => Some("displacement"),
        E::Warp { .. } => Some("warp"),
        E::OilPaint { .. } => Some("oil_paint"),
        E::MatchColor { .. } => Some("match_color"),
        E::MatchLight { .. } => Some("match_light"),
        E::InnerGlow { .. } => Some("inner_glow"),
        E::InnerShadow { .. } => Some("inner_shadow"),
        E::RimLight { .. } => Some("rim_light"),
        // NOTE: no "dither" arm on purpose. Ordered thresholds flip on
        // u8-quantized gradients (1/(levels-1) per flipped bit), the same
        // reason halftone/cel stay CPU. Its twin still compiles (honest
        // badge: no GPU claim).
        E::Checkerboard { .. } => Some("checkerboard"),
        E::GradientRamp { .. } => Some("gradient_ramp"),
        _ => None,
    }
}

/// Which stock plug-ins have native WGSL twins (the rest are multi-tap
/// spatial passes that run on the CPU convolution path, like blur).
pub fn stock_wgsl_plugins() -> Vec<StockPlugin> {
    project::stock::STOCK_WGSL_TWINS.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect_filters as ef;

    #[test]
    fn chain_safe_lists_stay_within_wgsl_twins() {
        // Chain-safe stock plugins without a fragment twin are served by
        // dedicated paths in the GPU engine: UV resample (chromatic
        // aberration / RGB split / emboss / edge / cartoon), multi-stage
        // marches (long shadow / halo / streaks / rays / flare), and the
        // separable box compute path (box blur / defocus).
        let multi_stage = [
            StockPlugin::ChromaticAberration,
            StockPlugin::RgbSplit,
            StockPlugin::Emboss,
            StockPlugin::EdgeDetect,
            StockPlugin::Cartoon,
            StockPlugin::LongShadow,
            StockPlugin::Halo,
            StockPlugin::Streaks,
            StockPlugin::LightRays,
            StockPlugin::GodRays,
            StockPlugin::LensFlare,
            StockPlugin::BoxBlur,
            StockPlugin::Defocus,
        ];
        let wgsl = stock_wgsl_plugins();
        for p in CHAIN_SAFE_STOCK {
            assert!(
                wgsl.contains(&p) || multi_stage.contains(&p),
                "{p:?} is chain-safe but has no WGSL twin or dedicated GPU path"
            );
        }
        // Built-in twins live in effect_filters, except these fx_pass-native
        // arms (see for_builtin / builtin_gpu_id).
        let fx_native = [
            "oil_paint",
            "match_color",
            "match_light",
            "inner_glow",
            "inner_shadow",
            "rim_light",
        ];
        let mut ids: Vec<&str> = ef::all_color_filters().iter().map(|f| f.id).collect();
        ids.extend(ef::all_uv_filters().iter().map(|f| f.id));
        ids.extend(ef::resample_filters().iter().map(|f| f.id));
        for id in CHAIN_SAFE_BUILTIN {
            assert!(
                ids.contains(&id) || fx_native.contains(&id),
                "{id} is chain-safe but has no filter twin"
            );
        }
    }

    #[test]
    fn uniforms_pack_roundtrip() {
        let u = FxUniforms::pack(
            &[1.0, 2.0, 3.0],
            &[[1.0, 0.0, 0.0, 1.0]],
            0.5,
            1920.0,
            1080.0,
            7.0,
        );
        assert_eq!(u.params[0], [1.0, 2.0, 3.0, 0.0]);
        assert_eq!(u.colors[0], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(u.colors[3], [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(u.misc, [0.5, 1920.0, 1080.0, 7.0]);
        assert_eq!(std::mem::size_of::<FxUniforms>(), 336);
    }

    #[test]
    fn every_wgsl_plugin_has_a_filter() {
        let color_ids: Vec<&str> = ef::all_color_filters().iter().map(|f| f.id).collect();
        let uv_ids: Vec<&str> = ef::all_uv_filters().iter().map(|f| f.id).collect();
        let resample_ids: Vec<&str> = ef::resample_filters().iter().map(|f| f.id).collect();
        // Slug of the plug-in id must appear in one of the registries
        // (resampling twins carry a `_resample` suffix).
        for plugin in stock_wgsl_plugins() {
            let slug = plugin.plugin_id().rsplit('.').next().unwrap();
            let want = format!("stock_{slug}");
            let want_resample = format!("stock_{slug}_resample");
            assert!(
                color_ids.contains(&want.as_str())
                    || uv_ids.contains(&want.as_str())
                    || resample_ids.contains(&want_resample.as_str()),
                "no WGSL twin for {}",
                plugin.plugin_id()
            );
        }
    }

    /// The project's `graph_capable` list and the renderer's twin table must
    /// agree, and every graph twin must be float-param only.
    #[test]
    fn graph_capable_matches_twin_table() {
        for plugin in StockPlugin::all() {
            let twin = FxPass::graph_stock_twin(*plugin);
            assert_eq!(
                twin.is_some(),
                plugin.graph_capable(),
                "graph_capable/twin mismatch for {:?}",
                plugin
            );
            if let Some((_, call, used, _)) = twin {
                assert!(
                    !call.contains("u.colors"),
                    "{plugin:?} has unsubstituted colour slots"
                );
                assert!(used > 0, "no floats detected in call for {plugin:?}");
            }
        }
    }

    /// Every graph-capable stock plug-in must compile as a StockOp inside
    /// an inline effect graph (catches WGSL arg arity and colour-slot
    /// substitution slips). Skips where no wgpu device exists.
    #[test]
    fn every_graph_stock_twin_compiles() {
        let _device_guard = crate::lock_device_tests();
        use project::modifier::{ModifierGraph, ModifierNode, NodeConnection, NodeKind};
        let Ok(gpu) = GpuContext::new_headless() else {
            return;
        };
        for plugin in project::stock::STOCK_GRAPH_CAPABLE {
            let desc = plugin.descriptor();
            let graph = ModifierGraph {
                nodes: vec![
                    ModifierNode::new("in", 0.0, 0.0, NodeKind::BaseValueIn),
                    ModifierNode::new(
                        "fx",
                        120.0,
                        0.0,
                        NodeKind::StockOp {
                            plugin: *plugin,
                            params: desc.params.iter().map(|p| p.default).collect(),
                        },
                    ),
                    ModifierNode::new("out", 300.0, 0.0, NodeKind::Output),
                ],
                connections: vec![
                    NodeConnection::new("in", "value", "fx", "in"),
                    NodeConnection::new("fx", "value", "out", "result"),
                ],
            };
            FxPass::for_graph(&gpu, &graph, wgpu::TextureFormat::Rgba8Unorm)
                .unwrap_or_else(|e| panic!("graph twin {plugin:?} failed: {e}"));
        }
    }

    /// GetLayerFactor's `factor`/`invert` outputs are scalars splatted to a
    /// vec4 bus: wiring either into any node parameter must still emit valid
    /// WGSL (a bare `(u.misc.x).a` fails validation and dropped the whole
    /// graph to the per-pixel CPU path). Skips without a wgpu device.
    #[test]
    fn factor_output_wires_compile() {
        let _device_guard = crate::lock_device_tests();
        use project::modifier::{ModifierGraph, ModifierNode, NodeConnection, NodeKind};
        let Ok(gpu) = GpuContext::new_headless() else {
            return;
        };
        for from_socket in ["factor", "invert"] {
            let graph = ModifierGraph {
                nodes: vec![
                    ModifierNode::new("in", 0.0, 0.0, NodeKind::BaseValueIn),
                    ModifierNode::new("fac", 0.0, 80.0, NodeKind::GetLayerFactor),
                    ModifierNode::new(
                        "curves",
                        120.0,
                        0.0,
                        NodeKind::StockOp {
                            plugin: StockPlugin::Curves,
                            params: vec![10.0],
                        },
                    ),
                    ModifierNode::new("out", 240.0, 0.0, NodeKind::Output),
                ],
                connections: vec![
                    NodeConnection::new("in", "value", "curves", "in"),
                    NodeConnection::new("fac", from_socket, "curves", "p0"),
                    NodeConnection::new("curves", "value", "out", "result"),
                ],
            };
            assert!(graph.is_color_clean());
            FxPass::for_graph(&gpu, &graph, wgpu::TextureFormat::Rgba8Unorm)
                .unwrap_or_else(|e| panic!("factor.{from_socket} wire must compile: {e}"));
        }
        // A vec4 bus into a Wgsl scalar parameter must broadcast, not nest
        // a vec4 inside the 4-component `p` constructor.
        let graph = ModifierGraph {
            nodes: vec![
                ModifierNode::new("in", 0.0, 0.0, NodeKind::BaseValueIn),
                ModifierNode::new("fac", 0.0, 80.0, NodeKind::GetLayerFactor),
                ModifierNode::new(
                    "wg",
                    120.0,
                    0.0,
                    NodeKind::Wgsl {
                        code: "return color * p;".to_string(),
                    },
                ),
                ModifierNode::new("out", 240.0, 0.0, NodeKind::Output),
            ],
            connections: vec![
                NodeConnection::new("in", "value", "wg", "color"),
                NodeConnection::new("fac", "factor", "wg", "p0"),
                NodeConnection::new("wg", "value", "out", "result"),
            ],
        };
        assert!(graph.is_color_clean());
        FxPass::for_graph(&gpu, &graph, wgpu::TextureFormat::Rgba8Unorm)
            .expect("factor wire into a Wgsl parameter must compile");
    }

    /// Spatial stock ops (twirl / directional blur) must emit valid graph
    /// WGSL, including two resampling kernels in one shader (the shared
    /// helper is prepended once), plus parameter sockets wired from a
    /// Constant. Skips without a wgpu device.
    #[test]
    fn spatial_stock_graph_twins_compile() {
        let _device_guard = crate::lock_device_tests();
        use project::modifier::{ModifierGraph, ModifierNode, NodeConnection, NodeKind};
        use project::ConstantMode;
        let Ok(gpu) = GpuContext::new_headless() else {
            return;
        };
        let graph = ModifierGraph {
            nodes: vec![
                ModifierNode::new("in", 0.0, 0.0, NodeKind::BaseValueIn),
                ModifierNode::new(
                    "k",
                    0.0,
                    80.0,
                    NodeKind::Constant {
                        mode: ConstantMode::Float,
                        value: 45.0,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    },
                ),
                ModifierNode::new(
                    "tw",
                    80.0,
                    0.0,
                    NodeKind::StockOp {
                        plugin: StockPlugin::Twirl,
                        params: vec![45.0, 50.0],
                    },
                ),
                ModifierNode::new(
                    "db",
                    160.0,
                    0.0,
                    NodeKind::StockOp {
                        plugin: StockPlugin::DirectionalBlur,
                        params: vec![30.0, 45.0],
                    },
                ),
                ModifierNode::new(
                    "xf",
                    200.0,
                    100.0,
                    NodeKind::Transform {
                        x: 0.0,
                        y: 0.0,
                        scale: 1.0,
                        rotation: 0.0,
                    },
                ),
                ModifierNode::new(
                    "cu",
                    240.0,
                    0.0,
                    NodeKind::StockOp {
                        plugin: StockPlugin::Curves,
                        params: vec![10.0, 0.0, 0.0, 0.0, 0.0],
                    },
                ),
                ModifierNode::new("out", 400.0, 0.0, NodeKind::Output),
            ],
            connections: vec![
                NodeConnection::new("in", "value", "tw", "in"),
                NodeConnection::new("k", "value", "tw", "p0"),
                NodeConnection::new("tw", "value", "db", "in"),
                NodeConnection::new("k", "value", "xf", "rotation"),
                NodeConnection::new("xf", "value", "cu", "in"),
                NodeConnection::new("cu", "value", "out", "result"),
            ],
        };
        assert!(
            graph.is_color_clean(),
            "spatial stock ops must be graph-clean"
        );
        FxPass::for_graph(&gpu, &graph, wgpu::TextureFormat::Rgba8Unorm)
            .expect("spatial stock graph compiles");
    }

    /// Float budget for a call template: a component mask extends to its
    /// last used component, a bare slot takes all four.
    #[test]
    fn params_used_counts_components() {
        assert_eq!(FxPass::params_used("fx(u.params[0].x)"), 1);
        assert_eq!(FxPass::params_used("fx(u.params[0].y)"), 2);
        assert_eq!(FxPass::params_used("fx(u.params[0].xy)"), 2);
        assert_eq!(FxPass::params_used("fx(u.params[1].w)"), 8);
        assert_eq!(FxPass::params_used("fx(u.params[0])"), 4);
        assert_eq!(FxPass::params_used("fx(u.params[0].x, u.params[1].y)"), 6);
        assert_eq!(FxPass::params_used("fx(u.misc.x)"), 0);
    }

    /// Wired stock params replace exactly their own float slot; wire
    /// expressions that carry their own `u.params` refs are never
    /// rescanned by the slot shift.
    #[test]
    fn param_wires_replace_only_their_own_slot() {
        let wired = vec![Some("drv".to_string()), None];
        let call = "fx(uv, color, u.params[0].x, u.params[0].y, u.params[1].z)";
        assert_eq!(
            FxPass::subst_param_wires(&FxPass::param_shift(call, 2), 2, &wired),
            "fx(uv, color, (vec4<f32>(drv)).r, u.params[2].y, u.params[3].z)"
        );
        let nested = vec![Some("f(u.params[0].x)".to_string())];
        assert_eq!(
            FxPass::subst_param_wires(
                &FxPass::param_shift("fx(uv, color, u.params[0])", 1),
                1,
                &nested
            ),
            "fx(uv, color, vec4<f32>((vec4<f32>(f(u.params[0].x))).r, u.params[1].y, u.params[1].z, u.params[1].w))"
        );
    }

    #[test]
    fn fragment_composer_parses() {
        let src = fx_fragment_src(
            ef::stock_posterize().wgsl,
            &[],
            "fx_stock_posterize(uv, color, u.params[0].x)",
        );
        let full = format!("{FX_VERT}\n{src}");
        naga::front::wgsl::parse_str(&full).expect("composed fx pass parses");
    }

    /// The four spatial node kinds must emit valid WGSL (ring helpers,
    /// fract wrap, rotation matrix). Skips where no wgpu device exists.
    /// The scalar/vertex families (Math/Lerp/Clamp/Remap/Smoothstep/Noise/
    /// Wave/Stepped/Make/Break/GetLayerFactor) must emit valid WGSL with
    /// every bus coercion path (scalar .r reads feeding vec positions and
    /// vec buses feeding scalar slots). Skips without a wgpu device.
    #[test]
    fn scalar_graph_twins_compile() {
        let _device_guard = crate::lock_device_tests();
        use project::modifier::{
            MathOp, ModifierGraph, ModifierNode, NodeConnection, NodeKind, WaveType,
        };
        let Ok(gpu) = GpuContext::new_headless() else {
            return;
        };
        let nodes = vec![
            ModifierNode::new("in", 0.0, 0.0, NodeKind::BaseValueIn),
            ModifierNode::new(
                "wave",
                0.0,
                0.0,
                NodeKind::Wave {
                    wave_type: WaveType::Sine,
                    frequency: 2.0,
                    amplitude: 0.5,
                    offset: 0.0,
                },
            ),
            ModifierNode::new(
                "math",
                0.0,
                0.0,
                NodeKind::Math {
                    op: MathOp::Multiply,
                    default_b: 2.0,
                },
            ),
            ModifierNode::new(
                "lerp",
                0.0,
                0.0,
                NodeKind::Lerp {
                    default_a: 0.0,
                    default_b: 1.0,
                },
            ),
            ModifierNode::new("clamp", 0.0, 0.0, NodeKind::Clamp { min: 0.0, max: 1.0 }),
            ModifierNode::new(
                "remap",
                0.0,
                0.0,
                NodeKind::Remap {
                    in_min: 0.0,
                    in_max: 1.0,
                    out_min: 0.0,
                    out_max: 100.0,
                },
            ),
            ModifierNode::new(
                "smooth",
                0.0,
                0.0,
                NodeKind::Smoothstep {
                    edge0: 0.0,
                    edge1: 1.0,
                },
            ),
            ModifierNode::new(
                "noise",
                0.0,
                0.0,
                NodeKind::Noise {
                    frequency: 1.0,
                    amplitude: 1.0,
                },
            ),
            ModifierNode::new("step", 0.0, 0.0, NodeKind::Stepped { steps: 8.0 }),
            ModifierNode::new("mk", 0.0, 0.0, NodeKind::MakeVector { dims: 2 }),
            ModifierNode::new("brk", 0.0, 0.0, NodeKind::BreakVector { dims: 2 }),
            ModifierNode::new(
                "blend",
                0.0,
                0.0,
                NodeKind::Blend {
                    mode: project::modifier::GraphBlendMode::Screen,
                    default_b: 0.0,
                },
            ),
            ModifierNode::new("gfac", 0.0, 0.0, NodeKind::GetLayerFactor),
            ModifierNode::new("mkcol", 0.0, 0.0, NodeKind::MakeColor),
            ModifierNode::new("out", 0.0, 0.0, NodeKind::Output),
        ];
        let conns = |pairs: &[(&str, &str, &str, &str)]| {
            pairs
                .iter()
                .map(|(a, sa, b, sb)| NodeConnection::new(*a, *sa, *b, *sb))
                .collect()
        };
        let mut graph = ModifierGraph {
            nodes,
            connections: vec![],
        };
        graph.connections = conns(&[
            ("in", "value", "wave", "factor"), // vec bus into scalar slot
            ("wave", "value", "math", "b"),    // scalar-shaped default path? no — bus into vec slot
            ("in", "value", "lerp", "a"),
            ("math", "value", "lerp", "weight"), // vec4 bus into weight
            ("lerp", "value", "clamp", "val"),
            ("clamp", "value", "remap", "val"),
            ("remap", "value", "smooth", "val"),
            ("smooth", "value", "noise", "factor"),
            ("noise", "value", "step", "val"),
            ("step", "value", "mk", "x"),
            ("mk", "value", "brk", "in"),
            ("brk", "value", "blend", "b"),
            ("in", "value", "blend", "a"),
            ("wave", "value", "blend", "weight"),
            ("blend", "value", "out", "result"),
        ]);
        assert!(graph.is_color_clean(), "scalar chain must be color-clean");
        FxPass::for_graph(&gpu, &graph, wgpu::TextureFormat::Rgba8Unorm)
            .expect("scalar graph with chained wires must compile");

        // Second case: GetLayerFactor + MakeColor slots reading channels.
        graph.connections = conns(&[
            ("gfac", "value", "mkcol", "r"),
            ("in", "value", "mkcol", "g"),
            ("mkcol", "value", "out", "result"),
        ]);
        assert!(
            graph.is_color_clean(),
            "make-color chain must be color-clean"
        );
        FxPass::for_graph(&gpu, &graph, wgpu::TextureFormat::Rgba8Unorm)
            .expect("make/break graph must compile");
    }

    #[test]
    fn spatial_graph_twins_compile() {
        let _device_guard = crate::lock_device_tests();
        use project::modifier::{ModifierGraph, ModifierNode, NodeConnection, NodeKind};
        let Ok(gpu) = GpuContext::new_headless() else {
            return;
        };
        let cases: Vec<ModifierGraph> = vec![
            // Transform/Tile: source-only graphs (no color input).
            ModifierGraph {
                nodes: vec![
                    ModifierNode::new(
                        "fx",
                        0.0,
                        0.0,
                        NodeKind::Transform {
                            x: 0.1,
                            y: -0.2,
                            scale: 1.5,
                            rotation: 30.0,
                        },
                    ),
                    ModifierNode::new("out", 200.0, 0.0, NodeKind::Output),
                ],
                connections: vec![NodeConnection::new("fx", "value", "out", "result")],
            },
            ModifierGraph {
                nodes: vec![
                    ModifierNode::new(
                        "fx",
                        0.0,
                        0.0,
                        NodeKind::Tile {
                            repeat_x: 3.0,
                            repeat_y: 2.0,
                        },
                    ),
                    ModifierNode::new("out", 200.0, 0.0, NodeKind::Output),
                ],
                connections: vec![NodeConnection::new("fx", "value", "out", "result")],
            },
            // Glow/Bloom: color-wired graphs (ring helpers must parse).
            ModifierGraph {
                nodes: vec![
                    ModifierNode::new("in", 0.0, 0.0, NodeKind::BaseValueIn),
                    ModifierNode::new(
                        "fx",
                        120.0,
                        0.0,
                        NodeKind::Glow {
                            radius: 0.05,
                            intensity: 1.5,
                        },
                    ),
                    ModifierNode::new("out", 300.0, 0.0, NodeKind::Output),
                ],
                connections: vec![
                    NodeConnection::new("in", "value", "fx", "color"),
                    NodeConnection::new("fx", "value", "out", "result"),
                ],
            },
            ModifierGraph {
                nodes: vec![
                    ModifierNode::new("in", 0.0, 0.0, NodeKind::BaseValueIn),
                    ModifierNode::new(
                        "fx",
                        120.0,
                        0.0,
                        NodeKind::Bloom {
                            threshold: 0.6,
                            radius: 0.08,
                            intensity: 2.0,
                        },
                    ),
                    ModifierNode::new("out", 300.0, 0.0, NodeKind::Output),
                ],
                connections: vec![
                    NodeConnection::new("in", "value", "fx", "color"),
                    NodeConnection::new("fx", "value", "out", "result"),
                ],
            },
        ];
        for graph in cases {
            let kind = graph
                .nodes
                .iter()
                .find(|n| n.id == "fx")
                .unwrap()
                .kind
                .title();
            FxPass::for_graph(&gpu, &graph, wgpu::TextureFormat::Rgba8Unorm)
                .unwrap_or_else(|e| panic!("{kind} graph must compile: {e}"));
        }
    }

    /// Transform must re-evaluate a wired input graph at the transformed
    /// UV (not just resample src_tex), including a wired offset param.
    #[test]
    fn transform_resamples_wired_input_graph() {
        let _device_guard = crate::lock_device_tests();
        use crate::device::RenderTarget;
        use project::modifier::{
            ConstantMode, ModifierGraph, ModifierNode, NodeConnection, NodeKind,
        };
        let Ok(gpu) = GpuContext::new_headless() else {
            return;
        };
        let graph = ModifierGraph {
            nodes: vec![
                ModifierNode::new(
                    "uv",
                    0.0,
                    0.0,
                    NodeKind::Wgsl {
                        code: "return vec4<f32>(uv.x, uv.y, 0.0, 1.0);".to_string(),
                    },
                ),
                ModifierNode::new(
                    "k",
                    0.0,
                    80.0,
                    NodeKind::Constant {
                        mode: ConstantMode::Float,
                        value: 0.25,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    },
                ),
                ModifierNode::new(
                    "xf",
                    120.0,
                    0.0,
                    NodeKind::Transform {
                        x: 0.0,
                        y: 0.0,
                        scale: 1.0,
                        rotation: 0.0,
                    },
                ),
                ModifierNode::new("out", 240.0, 0.0, NodeKind::Output),
            ],
            connections: vec![
                NodeConnection::new("uv", "value", "xf", "color"),
                NodeConnection::new("k", "value", "xf", "x"),
                NodeConnection::new("xf", "value", "out", "result"),
            ],
        };
        assert!(graph.is_color_clean());
        let fmt = wgpu::TextureFormat::Rgba8Unorm;
        let pass = FxPass::for_graph(&gpu, &graph, fmt).expect("wired Transform compiles");
        let src = RenderTarget::with_format(&gpu, 16, 16, fmt).expect("src target");
        let dst = RenderTarget::with_format(&gpu, 16, 16, fmt).expect("dst target");
        src.write_texture_rgba(&gpu, &[0u8; 16 * 16 * 4]);
        let uniforms = FxUniforms::pack(&pass.graph_params, &[], 0.0, 16.0, 16.0, 0.0);
        pass.render(&gpu, src.view(), &dst, uniforms);
        let px = dst.read_texture_to_cpu(&gpu).expect("readback");
        let (x, y) = (12usize, 8usize);
        let i = (y * 16 + x) * 4;
        let u = (x as f32 + 0.5) / 16.0;
        let expected_r = ((u - 0.25) * 255.0).round() as i32;
        let got_r = px[i] as i32;
        assert!(
            (got_r - expected_r).abs() <= 2,
            "Transform must evaluate its wired input at uv.x - 0.25: got {got_r}, expected ~{expected_r}"
        );
    }

    /// Every `for_stock` arm must compile to a real pipeline (arity slips
    /// used to fail here and were swallowed by `let _` at the call site).
    /// Skips gracefully where no wgpu device exists at all.
    #[test]
    fn every_for_stock_arm_compiles() {
        let _device_guard = crate::lock_device_tests();
        use StockPlugin as S;
        let Ok(gpu) = GpuContext::new_headless() else {
            return;
        };
        for plugin in [
            S::Posterize,
            S::Threshold,
            S::FilmGrain,
            S::Scanlines,
            S::Crop,
            S::TemperatureTint,
            S::SpillSuppress,
            S::DifferenceKey,
            S::Wave,
            S::Ripple,
            S::Twirl,
            S::Bulge,
            S::Spherize,
            S::LensDistortion,
            S::Mirror,
            S::Repeat,
            S::Offset,
            S::Pixelate,
            S::Mosaic,
            S::ChromaticAberration,
            S::RgbSplit,
            S::Emboss,
            S::EdgeDetect,
            S::Cartoon,
            S::Halftone,
            S::Card3d,
            S::CornerPin,
            S::Reframe,
            S::Liquify,
            S::Curves,
            S::ColorBalance,
            S::ColorWheels,
            S::LightLeak,
            S::Solid,
            S::GridGen,
            S::Shapes,
            S::Saber,
            S::Halo,
            S::Streaks,
            S::LightRays,
            S::GodRays,
            S::LensFlare,
        ] {
            FxPass::for_stock(&gpu, plugin, wgpu::TextureFormat::Rgba8Unorm)
                .unwrap_or_else(|e| panic!("for_stock {plugin:?} failed: {e}"));
        }
    }

    /// Every `for_builtin` arm must compile to a real pipeline, same
    /// bar as the stock arms above. Skips where no wgpu device exists.
    #[test]
    fn every_for_builtin_arm_compiles() {
        let _device_guard = crate::lock_device_tests();
        let Ok(gpu) = GpuContext::new_headless() else {
            return;
        };
        for id in CHAIN_SAFE_BUILTIN.into_iter().chain(["cel_shading"]) {
            FxPass::for_builtin(&gpu, id, wgpu::TextureFormat::Rgba8Unorm)
                .unwrap_or_else(|e| panic!("for_builtin {id} failed: {e}"));
        }
        // Merge machinery variants compile (screen doubles for bloom-style
        // stages; shadow_under serves the stock Long Shadow path).
        FxMergePass::unsharp(&gpu, wgpu::TextureFormat::Rgba8Unorm).expect("unsharp compiles");
        FxMergePass::screen(&gpu, wgpu::TextureFormat::Rgba8Unorm).expect("screen compiles");
        FxMergePass::shadow_under(&gpu, wgpu::TextureFormat::Rgba8Unorm)
            .expect("shadow_under compiles");
        FxPass::bright_extract(&gpu, wgpu::TextureFormat::Rgba8Unorm).expect("bright compiles");
        FxPass::shadow_march(&gpu, wgpu::TextureFormat::Rgba8Unorm).expect("march compiles");
        FxPass::blit(&gpu, wgpu::TextureFormat::Rgba8Unorm).expect("blit compiles");
    }

    /// Identity blit round-trip over a gradient: upload + linear sample +
    /// store must preserve bytes (isolates transport from twin math).
    #[test]
    fn blit_round_trips_gradient_bytes() {
        let _device_guard = crate::lock_device_tests();
        use crate::device::RenderTarget;
        let Ok(gpu) = GpuContext::new_headless() else {
            return;
        };
        let fmt = wgpu::TextureFormat::Rgba8Unorm;
        // Identity blit round-trip over a gradient: upload + linear
        // sample + store must preserve bytes (isolates transport from
        // twin math).
        let big = RenderTarget::with_format(&gpu, 64, 64, fmt).expect("big");
        let bigout = RenderTarget::with_format(&gpu, 64, 64, fmt).expect("bigout");
        let mut grad = vec![0u8; 64 * 64 * 4];
        for y in 0..64 {
            for x in 0..64 {
                let i = (y * 64 + x) * 4;
                grad[i] = (x as f32 / 63.0 * 255.0).round() as u8;
                grad[i + 1] = (y as f32 / 63.0 * 255.0).round() as u8;
                grad[i + 2] = 102u8;
                grad[i + 3] = 255u8;
            }
        }
        big.write_texture_rgba(&gpu, &grad);
        let blitpass = FxPass::blit(&gpu, fmt).expect("blit compiles");
        let bu = FxUniforms::pack(&[], &[], 0.0, 64.0, 64.0, 0.0);
        blitpass.render(&gpu, big.view(), &bigout, bu);
        let pxc = bigout.read_texture_to_cpu(&gpu).expect("readback");
        let j = (11 * 64 + 32) * 4;
        assert_eq!(
            &pxc[j..j + 4],
            &[130u8, 45, 102, 255],
            "blit must round-trip, got {:?}",
            &pxc[j..j + 4]
        );
    }

    /// Fragment passes must agree with the CPU row convention (row 0 =
    /// top): cropping the top half clears the first rows, not the last.
    #[test]
    fn fx_pass_preserves_orientation() {
        let _device_guard = crate::lock_device_tests();
        use crate::device::RenderTarget;
        use StockPlugin as S;
        let Ok(gpu) = GpuContext::new_headless() else {
            return;
        };
        let pass = FxPass::for_stock(&gpu, S::Crop, wgpu::TextureFormat::Rgba8Unorm)
            .expect("crop pass compiles");
        let src = RenderTarget::with_format(&gpu, 4, 4, wgpu::TextureFormat::Rgba8Unorm)
            .expect("src target");
        let dst = RenderTarget::with_format(&gpu, 4, 4, wgpu::TextureFormat::Rgba8Unorm)
            .expect("dst target");
        src.write_texture_rgba(&gpu, &[255u8; 4 * 4 * 4]);
        let uniforms = FxUniforms::pack(&[0.0, 50.0, 0.0, 0.0], &[], 0.0, 4.0, 4.0, 0.0);
        pass.render(&gpu, src.view(), &dst, uniforms);
        let px = dst.read_texture_to_cpu(&gpu).expect("readback");
        assert_eq!(px.len(), 4 * 4 * 4);
        // Top rows cleared, bottom rows intact.
        assert_eq!(
            &px[0..8],
            &[0u8; 8],
            "row 0 must clear, got {:?}",
            &px[0..16]
        );
        assert_eq!(
            &px[48..64],
            &[255u8; 16],
            "row 3 must survive, got {:?}",
            &px[48..64]
        );
    }

    /// A Transform node in an effect graph can move content outside its
    /// original layer box into the padded work buffer without being
    /// clipped, and its UV offsets stay in content-size units.
    #[test]
    fn graph_transform_uses_padded_buffer_offsets() {
        let _device_guard = crate::lock_device_tests();
        use crate::device::RenderTarget;
        use project::modifier::{ModifierGraph, ModifierNode, NodeConnection, NodeKind};
        let Ok(gpu) = GpuContext::new_headless() else {
            return;
        };
        let graph = ModifierGraph {
            nodes: vec![
                ModifierNode::new("in", 0.0, 0.0, NodeKind::BaseValueIn),
                ModifierNode::new(
                    "xf",
                    120.0,
                    0.0,
                    NodeKind::Transform {
                        x: 0.6,
                        y: 0.0,
                        scale: 1.0,
                        rotation: 0.0,
                    },
                ),
                ModifierNode::new("out", 240.0, 0.0, NodeKind::Output),
            ],
            connections: vec![
                NodeConnection::new("in", "value", "xf", "color"),
                NodeConnection::new("xf", "value", "out", "result"),
            ],
        };
        let fmt = wgpu::TextureFormat::Rgba8Unorm;
        let pass = FxPass::for_graph(&gpu, &graph, fmt).expect("Transform graph compiles");
        let content = 40u32;
        let pad = (project::modifier::graph_padding(&graph, content as f32, content as f32).ceil())
            as u32;
        let w = content + 2 * pad;
        assert!(pad >= 24, "padding must cover the 0.6 offset, got {pad}");
        let mut src = vec![0u8; (w * w * 4) as usize];
        for y in (pad + 15)..(pad + 25) {
            for x in (pad + 15)..(pad + 25) {
                let i = ((y * w + x) * 4) as usize;
                src[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let src_t = RenderTarget::with_format(&gpu, w, w, fmt).expect("src target");
        let dst = RenderTarget::with_format(&gpu, w, w, fmt).expect("dst target");
        src_t.write_texture_rgba(&gpu, &src);
        let uniforms =
            FxUniforms::pack(&pass.graph_params, &[], 0.0, w as f32, w as f32, pad as f32);
        pass.render(&gpu, src_t.view(), &dst, uniforms);
        let px = dst.read_texture_to_cpu(&gpu).expect("readback");
        // Content occupied [pad, pad+content); the moved square must be
        // visible outside the original right edge (x >= pad + content).
        let moved_x = (pad + 20) as usize + (0.6 * content as f32).round() as usize;
        let left_edge = px[(((pad + 20) as usize * w as usize + moved_x) * 4 + 3) as usize];
        assert!(
            left_edge > 128,
            "transformed content clipped at layer edge: {left_edge}"
        );
        let mut sum_x = 0.0f32;
        let mut weight = 0.0f32;
        for y in 0..w {
            for x in 0..w {
                let a = px[((y * w + x) * 4 + 3) as usize] as f32;
                sum_x += x as f32 * a;
                weight += a;
            }
        }
        let cx = sum_x / weight.max(1.0);
        // Center moved right by 0.6 * content = 24px from (pad + 20).
        assert!(
            (cx - ((pad + 20) as f32 + 0.6 * content as f32)).abs() <= 2.0,
            "Transform offset drifted on padded buffer: centroid {cx}"
        );
    }
}
