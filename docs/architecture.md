# Architecture

## Overview

The motion graphics and compositing application follows a modular architecture separating the native editor UI from the underlying composition engine, project data model, and hardware-accelerated render pipeline.

## System Layers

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

## Workspace Crates

- `crates/application`: Native desktop binary (GPUI Kit). Editor UI lives here as modules — `panels` (Project/Viewer/Properties/Effects/Plugins/Presets/Timeline), `state` (editing commands, undo/redo, playback), `modifier_graph_view` (node-graph editor), `raster` (CPU viewport rasterizer), `widgets`, `color_editor`, `video` (ffmpeg frame decode).
- `crates/project`: Pure Rust data model — Project, Composition, Layer, Asset, keyframe/property system, effects, modifier graphs, plugins, validation, JSON serialization.
- `crates/compositor`: Composition evaluation engine — scene graph, topological evaluation sort, nested pre-comps, track mattes, modifier-graph folding.
- `crates/renderer`: wgpu GPU layer — device/targets, blit + compute blur, Shader Lab compiler, GPU twins for the chain-safe subset of effects.
- `crates/raster`: CPU viewport rasterizer extracted from the application crate (solids/shapes/text/images/video frames, masks, CPU effect twins, GPU chain bridging).
- `crates/export`: UI/GPU-free exporter — MP4/WebM (ffmpeg), GIF, PNG sequence/still; frame rasterization injected as a callback.
