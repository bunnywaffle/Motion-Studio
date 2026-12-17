# Effect implementation paths (inventory)

Generated during the audit refactor (Phase 4). One row per stock plug-in /
built-in effect showing which implementations exist. CPU raster is the
reference implementation; GPU twins must match it within u8 rounding to
join a chain-safe list.

The registries themselves live in one place: `project::stock`
(`STOCK_WGSL_TWINS`, `STOCK_GRAPH_CAPABLE`, `CHAIN_SAFE_STOCK`);
`renderer::fx_pass` derives/re-exports them.

## Stock plug-ins (`project::StockPlugin`, CPU: `crates/raster/src/stock.rs`)

| Plug-in | WGSL twin (`stock_wgsl_plugins`) | u8 chain-safe (`CHAIN_SAFE_STOCK`) |
|---|---|---|
| Curves | yes | yes |
| ColorBalance | yes | yes |
| ColorWheels | yes | yes |
| TemperatureTint | yes | yes |
| Posterize | yes | yes |
| Threshold | yes | — |
| BoxBlur | — | yes |
| DirectionalBlur | yes | yes |
| RadialBlur | yes | yes |
| ZoomBlur | yes | yes |
| MotionBlur | yes | yes |
| Defocus | — | yes |
| Bokeh | — | — |
| Bilateral | yes | yes |
| Glow | — | — |
| Glare | — | — |
| Glint | — | — |
| LightRays | — | yes |
| GodRays | — | yes |
| LensFlare | — | yes |
| LightLeak | yes | yes |
| Streaks | — | yes |
| Halo | — | yes |
| LongShadow | — | yes |
| Saber | yes | — |
| TurbulentDisplace | — | — |
| Wave | yes | yes |
| Ripple | yes | yes |
| Twirl | yes | yes |
| Bulge | yes | yes |
| Spherize | yes | yes |
| LensDistortion | yes | yes |
| ChromaticAberration | — | yes |
| MeshWarp | yes | — |
| Liquify | yes | yes |
| EdgeDetect | — | yes |
| Cartoon | — | yes |
| Halftone | yes | — |
| Sketch | — | — |
| Emboss | — | yes |
| Pixelate | yes | yes |
| Mosaic | yes | yes |
| Vhs | — | — |
| RgbSplit | — | yes |
| Scanlines | yes | yes |
| Glitch | — | — |
| FilmGrain | yes | — |
| FractalNoise | yes | — |
| Turbulence | — | — |
| Dust | yes | — |
| Scratches | yes | — |
| FilmDamage | — | — |
| Flicker | yes | — |
| GateWeave | — | — |
| DifferenceKey | yes | yes |
| SpillSuppress | yes | yes |
| MatteChoker | — | — |
| MatteBlur | — | — |
| Erode | — | — |
| Dilate | — | — |
| KeyCleaner | — | — |
| TransformFx | — | — |
| Crop | yes | yes |
| CornerPin | yes | yes |
| Card3d | yes | yes |
| Mirror | yes | yes |
| Repeat | yes | yes |
| Offset | yes | yes |
| Reframe | yes | yes |
| Denoise | — | — |
| Deband | — | — |
| Degrain | — | — |
| Deblur | — | — |
| DustRemoval | — | — |
| ScratchRemoval | — | — |
| DeadPixel | — | — |
| Solid | yes | yes |
| FractalGen | yes | — |
| GridGen | yes | yes |
| Shapes | yes | yes |
| PlasmaGen | yes | — |
| Particles | yes | — |

## Built-in effects (CPU: `crates/raster/src/effects.rs`, GPU: `crates/renderer/src/effect_filters.rs` via `fx_pass`)

| Evaluated variant | GPU id (`builtin_gpu_id`) | u8 chain-safe |
|---|---|---|
| BrightnessContrast | brightness_contrast | yes |
| Tint | tint | yes |
| Levels | levels | yes |
| HueSaturation | hue_saturation | yes |
| Invert | invert | yes |
| Exposure | exposure | yes |
| Vibrance | vibrance | yes |
| ChromaKey | chroma_key | yes |
| LumaKey | luma_key | yes |
| SwapColor | swap_color | yes |
| Vignette | vignette | yes |
| DisplacementMap | displacement | yes |
| Warp | warp | yes |
| OilPaint | oil_paint | yes |
| MatchColor | match_color | yes |
| MatchLight | match_light | yes |
| InnerGlow | inner_glow | yes |
| RimLight | rim_light | yes |
| Checkerboard | checkerboard | yes |
| GradientRamp | gradient_ramp | yes |

## Notes

- `CHAIN_SAFE_*` lists are hand-audited parity subsets (u8 rounding safe), not
  derived from the WGSL-twin lists: membership means the composited result is
  indistinguishable from the CPU path. Compiled-but-not-chain-safe twins still
  back the node-graph GPU path and the effects-panel GPU badge.
- Multi-pass kernels (box/defocus blur, glow/bloom family, warp via CPU
  convolution paths) run on dedicated renderer pipelines or stay CPU.
- Removed in this phase (test-only, superseded): `renderer::cache::TextureCache`,
  `renderer::shader::CustomShaderPipeline` (superseded by `shader_lab`),
  `renderer::blit::BlitPipeline` (superseded by `FxPass` quads).
- Full single-source-of-truth unification (descriptor-driven generation of the
  CPU matcher + WGSL) remains future work; the registries above are the current
  source of truth and are cross-checked by `fx_pass` tests
  (`every_wgsl_plugin_has_a_filter`, `graph_capable_matches_twin_table`).
