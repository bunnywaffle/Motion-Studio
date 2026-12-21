# Motion Studio

A native, cross-platform motion graphics, visual effects, and 2D compositing desktop application built in Rust with GPUI Kit and wgpu.

[Website](https://bunnywaffle.github.io/Motion-Studio/) · [Download](https://github.com/bunnywaffle/Motion-Studio/releases/latest) · [Architecture](docs/architecture.md)

![Motion Studio overview](docs/images/app-overview.png)

## Overview

Motion Effect is designed for:
- Motion graphics design and vector animation
- 2D compositing and multi-layer blending
- Video and audio sequencing
- Procedural visual effects and procedural graphics
- Extensible effect pipelines

## Architecture

Motion Effect employs a clean, decoupled modular workspace architecture:

```text
+-------------------------------------------------------------+
|                          GPUI Kit                           |
|      (Main Window, Native Menus, Docking, Panels, Tabs)      |
+-------------------------------------------------------------+
                              |
+-------------------------------------------------------------+
|                          Editor UI                          |
|  (Project Panel, Viewer Panel, Properties, Timeline, etc.)  |
+-------------------------------------------------------------+
                              |
+-------------------------------------------------------------+
|                       Application API                       |
|           (Commands, Undo/Redo, Project Management)         |
+-------------------------------------------------------------+
                              |
+-------------------------------------------------------------+
|                         Compositor                          |
|             (Evaluation, Render Graph, Caching)             |
+-------------------------------------------------------------+
                              |
+-------------------------------------------------------------+
|                          Renderer                           |
|                       (wgpu Pipeline)                       |
+-------------------------------------------------------------+
```

### Crates
- `crates/application`: Native desktop binary + library (GPUI Kit), 4-region docking layout (`ProjectPanel`, `CompositionViewerPanel`, `PropertiesPanel`, `TimelinePanel`, `EffectsPanel` in `panels/`; editing commands/undo/playback in `state/`; node-graph editor in `modifier_graph_view`).
- `crates/project`: Pure Rust core project model (`Project`, `Composition`, `Layer`, `LayerSource`, `Transform`, `Property<T>`, `Asset`, `BlendMode`, `Color`, `TimeCode`, `Marker`) with full serialization conforming to Section 16 format.
- `crates/compositor`: Pure Rust scene graph and composition evaluation engine supporting topological evaluation sort (resolving parent-child transform dependencies) and painter's composite rendering order.
- `crates/renderer`: Hardware-accelerated GPU render pipeline with wgpu and compute shaders.
- `crates/raster`: CPU viewport rasterizer extracted from the application (solids/shapes/text/images/video frames, masks, blending, CPU effect twins with GPU bridging via `renderer`).
- `crates/export`: Composition renderer that turns an evaluated project into a deliverable file: H.264 MP4, VP9 WebM, animated GIF, numbered PNG sequence, or a single PNG still. Frame rasterization is injected as a callback, so the exporter stays free of UI and GPU dependencies and is fully unit-tested with synthetic frames.

## Rendering a Composition

Any composition can be rendered to a file from the application:

1. Open **File ▸ Export Composition…** (or press `Ctrl+M`).
2. Pick a format — MP4, WebM, GIF, PNG Sequence, or PNG Still.
3. Press **Render** and choose the destination.

Details:
- Frames are rasterized by the same CPU viewport pipeline that draws the composition viewer, so the export matches what you see (masks, blends, effects, parenting, keyframes and all).
- Output is always at full composition resolution; GIFs are downscaled to a capped longest side and resampled to their own frame rate.
- The render runs on a background thread with a live progress bar, so the UI stays responsive.
- MP4 and WebM muxing shells out to `ffmpeg`. It is found via `FFMPEG_PATH` or `PATH`; if it is missing, those formats transparently fall back to writing the PNG sequence and report it in the status bar.
- PNG Still exports exactly the playhead frame; every other format exports the composition's full duration.

## Modifier Graphs — Link Anything to Anything

Every numeric property can carry its own node graph that reshapes its value every frame. Right-click any property row and pick **Modifier Graph…** (the workflow icon opens graphs already bound).

- **Anything drives anything**: a `Driver Link` node reads any property on any layer — transform, opacity, effect params, shape scalars (size, stroke width, dash…), text scalars — and the graph's `Output` writes to the bound property. Driver chains are allowed and cycle-guarded.
- **Bindable targets**: opacity, transform (position/scale/rotation/anchor), every effect scalar, shape scalars, text scalars (size, tracking, leading, …), and mask opacity/feather/expansion. (Colors stay out: the graph engine is scalar/float.)
- **Nodes**: sources (`Base Value In`, `Constant`, `Get Layer Factor`, `Driver Link`), math (`Math` + − × ÷ ^, `Lerp`, `Clamp`, `Remap`, `Smoothstep`, `Stepped`), generators (`Noise`, `Wave` sine/triangle/square), and `Output`.
- **Starter combos**:
  - *Progress wipe*: `Get Layer Factor` → `Smoothstep` → `Output` on Trim End or Opacity.
  - *Pulse*: `Wave (Sine)` → `Output` on Scale or Opacity.
  - *Jitter*: `Noise` → `Clamp` → `Output` on Position X.
  - *Follower*: `Driver Link` (leader's Position X) → `Math (+offset)` → `Output` on the follower.
  - *Quantized spin*: `Get Layer Factor` → `Stepped` → `Remap` 0→360 → `Output` on Rotation.

## Building and Running

### Prerequisites
- [Rust](https://www.rust-lang.org/) (edition 2021, 1.80+)
- Windows, macOS, or Linux

### Build & Run
```bash
# Build the workspace
cargo build --workspace

# Run the desktop application
cargo run -p application

# Run the test suite
cargo test --workspace

# Run Clippy checks
cargo clippy --workspace --all-targets -- -D warnings
```

## Status
- **Phase 0 (Repository & Build System)**: 100% Complete
- **Phase 1 (Core Engine Architecture)**: 100% Complete
- **Phase 2 (Hardware-Accelerated Rendering Architecture)**: Complete — GPU effect twins + GPU layer compositor wired into the viewport/export path (CPU fallback preserved)
- **Composition export**: Complete — MP4 / WebM / GIF / PNG sequence / PNG still, background rendering with live progress

## License
MIT OR Apache-2.0

