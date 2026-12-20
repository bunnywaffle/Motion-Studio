//! GPU layer compositor (Phase 2.3 foundation).
//!
//! Composites CPU-rasterized layer buffers (straight-alpha RGBA8) onto a
//! background on the GPU: per layer, a blend shader samples the source
//! through a dst->src UV transform and composites it over the running
//! composite with the layer's blend mode, opacity, and the same formulas
//! as the CPU reference (`raster::pixel::blend_color` / `blend_over_at`).
//!
//! `raster::comp` routes eligible layers (no pending CPU aura stages)
//! through this pass in segments, flushing at adjustment layers and
//! falling back to the CPU blit+blend path on any GPU miss.

use crate::device::{DoubleBufferedTarget, GpuContext, GpuError};
use project::BlendMode;

const WGSL: &str = r#"
struct Uniforms {
    transform: array<vec4<f32>, 3>,
    opacity: f32,
    blend: u32,
    dst_size: vec2<f32>,
    pad: vec2<f32>,
}

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var dst_tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var<uniform> u: Uniforms;

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    var pos = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4<f32>(pos[vi], 0.0, 1.0);
}

fn lum(c: vec3<f32>) -> f32 {
    return 0.3 * c.x + 0.59 * c.y + 0.11 * c.z;
}

fn clip_color(c: vec3<f32>) -> vec3<f32> {
    let l = lum(c);
    let n = min(c.x, min(c.y, c.z));
    let x = max(c.x, max(c.y, c.z));
    var r = c;
    if n < 0.0 {
        let denom = max(l - n, 1e-6);
        r = vec3<f32>(l + (r.x - l) * l / denom, l + (r.y - l) * l / denom, l + (r.z - l) * l / denom);
    }
    if x > 1.0 {
        let d2 = max(x - l, 1e-6);
        r = vec3<f32>(l + (r.x - l) * (1.0 - l) / d2, l + (r.y - l) * (1.0 - l) / d2, l + (r.z - l) * (1.0 - l) / d2);
    }
    return r;
}

fn sat(c: vec3<f32>) -> f32 {
    return max(c.x, max(c.y, c.z)) - min(c.x, min(c.y, c.z));
}

fn set_lum(c: vec3<f32>, l: f32) -> vec3<f32> {
    let d = l - lum(c);
    return clip_color(c + vec3<f32>(d));
}

fn set_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
    let mn = min(c.x, min(c.y, c.z));
    let mx = max(c.x, max(c.y, c.z));
    if mx <= mn {
        return vec3<f32>(0.0);
    }
    var arr = array<f32, 3>(c.x, c.y, c.z);
    for (var i = 0u; i < 3u; i++) {
        if abs(arr[i] - mx) < 1e-6 {
            arr[i] = s;
        } else if abs(arr[i] - mn) < 1e-6 {
            arr[i] = 0.0;
        } else {
            arr[i] = (arr[i] - mn) * s / (mx - mn);
        }
    }
    return vec3<f32>(arr[0], arr[1], arr[2]);
}

fn blend_vivid(s: f32, d: f32) -> f32 {
    if s <= 0.5 {
        if s <= 0.0 { return 0.0; }
        return 1.0 - (1.0 - d) / (2.0 * s);
    }
    if s >= 1.0 { return 1.0; }
    return d / (2.0 * (1.0 - s));
}

fn blend_ch(mode: u32, d: f32, s: f32) -> f32 {
    switch mode {
        case 2u: { return d * s; }
        case 3u: { return 1.0 - (1.0 - d) * (1.0 - s); }
        case 4u: { if d < 0.5 { return 2.0 * d * s; } return 1.0 - 2.0 * (1.0 - d) * (1.0 - s); }
        case 5u: { return min(d, s); }
        case 6u: { return max(d, s); }
        case 7u: { if s >= 1.0 { return 1.0; } return min(d / (1.0 - s), 1.0); }
        case 8u: { if s <= 0.0 { return 0.0; } return max(1.0 - (1.0 - d) / s, 0.0); }
        case 9u: { if s < 0.5 { return 2.0 * d * s; } return 1.0 - 2.0 * (1.0 - d) * (1.0 - s); }
        case 10u: {
            if s <= 0.5 { return d - (1.0 - 2.0 * s) * d * (1.0 - d); }
            if d <= 0.25 { return d + (2.0 * s - 1.0) * (((16.0 * d - 12.0) * d + 4.0) * d); }
            return d + (2.0 * s - 1.0) * (sqrt(d) - d);
        }
        case 11u: { return abs(d - s); }
        case 12u: { return d + s - 2.0 * d * s; }
        case 17u, 20u: { return d + s; }
        case 18u: { return d - s; }
        case 19u: { return d + s - 1.0; }
        case 21u: { return blend_vivid(s, d); }
        case 22u: { return d + 2.0 * s - 1.0; }
        case 23u: { if s > 0.5 { return max(d, 2.0 * (s - 0.5)); } return min(d, 2.0 * s); }
        case 24u: { if blend_vivid(s, d) >= 0.5 { return 1.0; } return 0.0; }
        case 25u: { if d <= 0.0 { return 0.0; } if s <= 0.0 { return 1.0; } return d / s; }
        default: { return s; }
    }
}

fn blend_color(mode: u32, dst: vec3<f32>, src: vec3<f32>) -> vec3<f32> {
    switch mode {
        case 13u: { return clamp(set_lum(set_sat(src, sat(dst)), lum(dst)), vec3<f32>(0.0), vec3<f32>(1.0)); }
        case 14u: { return clamp(set_lum(set_sat(dst, sat(src)), lum(dst)), vec3<f32>(0.0), vec3<f32>(1.0)); }
        case 15u: { return clamp(set_lum(src, lum(dst)), vec3<f32>(0.0), vec3<f32>(1.0)); }
        case 16u: { return clamp(set_lum(dst, lum(src)), vec3<f32>(0.0), vec3<f32>(1.0)); }
        default: {
            return vec3<f32>(
                clamp(blend_ch(mode, dst.x, src.x), 0.0, 1.0),
                clamp(blend_ch(mode, dst.y, src.y), 0.0, 1.0),
                clamp(blend_ch(mode, dst.z, src.z), 0.0, 1.0),
            );
        }
    }
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let dst_uv = frag.xy / u.dst_size;
    let dst = textureSample(dst_tex, samp, dst_uv);
    let t = u.transform;
    let w = t[0].z * dst_uv.x + t[1].z * dst_uv.y + t[2].z;
    if w <= 1e-6 {
        return dst;
    }
    let src_uv = vec2<f32>(
        (t[0].x * dst_uv.x + t[1].x * dst_uv.y + t[2].x) / w,
        (t[0].y * dst_uv.x + t[1].y * dst_uv.y + t[2].y) / w,
    );
    if src_uv.x < 0.0 || src_uv.x > 1.0 || src_uv.y < 0.0 || src_uv.y > 1.0 {
        return dst;
    }
    let src = textureSample(src_tex, samp, src_uv);
    let sa = src.a * u.opacity;
    if sa <= 0.0 {
        return dst;
    }
    if u.blend == 1u {
        let h = ((u32(frag.x) * 0x85ebca6bu) ^ (u32(frag.y) * 0xc2b2ae35u)) % 1000u;
        if f32(h) / 1000.0 > sa {
            return dst;
        }
        return vec4<f32>(src.rgb, 1.0);
    }
    let bc = blend_color(u.blend, dst.rgb, src.rgb);
    let da = dst.a;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-6 {
        return vec4<f32>(0.0);
    }
    let premult = bc * sa + dst.rgb * da * (1.0 - sa);
    return vec4<f32>(premult / out_a, out_a);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuCompUniforms {
    transform: [[f32; 4]; 3],
    opacity: f32,
    blend: u32,
    dst_size: [f32; 2],
    pad: [f32; 4],
}

/// One layer to composite: straight-alpha RGBA8 pixels plus the
/// destination-UV -> source-UV transform (column-major, as vec4 columns;
/// `src_uv.x = t[0].x*dst.x + t[1].x*dst.y + t[2].x`, likewise for y).
pub struct GpuCompositeLayer<'a> {
    pub pixels: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub dst_to_src: [[f32; 4]; 3],
    pub opacity: f32,
    pub blend: BlendMode,
}

fn blend_id(mode: BlendMode) -> u32 {
    match mode {
        BlendMode::Normal => 0,
        BlendMode::Dissolve => 1,
        BlendMode::Multiply => 2,
        BlendMode::Screen => 3,
        BlendMode::Overlay => 4,
        BlendMode::Darken => 5,
        BlendMode::Lighten => 6,
        BlendMode::ColorDodge => 7,
        BlendMode::ColorBurn => 8,
        BlendMode::HardLight => 9,
        BlendMode::SoftLight => 10,
        BlendMode::Difference => 11,
        BlendMode::Exclusion => 12,
        BlendMode::Hue => 13,
        BlendMode::Saturation => 14,
        BlendMode::Color => 15,
        BlendMode::Luminosity => 16,
        BlendMode::Add => 17,
        BlendMode::Subtract => 18,
        BlendMode::LinearBurn => 19,
        BlendMode::LinearDodge => 20,
        BlendMode::VividLight => 21,
        BlendMode::LinearLight => 22,
        BlendMode::PinLight => 23,
        BlendMode::HardMix => 24,
        BlendMode::Divide => 25,
    }
}

/// Blend compositor over a ping-pong pair of RGBA8 targets.
pub struct GpuCompositor {
    pipeline: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buffer: wgpu::Buffer,
    targets: std::sync::Mutex<Vec<DoubleBufferedTarget>>,
    layer_textures: std::sync::Mutex<Vec<(u32, u32, wgpu::Texture)>>,
    serial: std::sync::Mutex<()>,
}

impl GpuCompositor {
    pub fn new(gpu: &GpuContext) -> Result<Self, String> {
        let device = gpu.device();
        naga::front::wgsl::parse_str(WGSL)
            .map_err(|e| format!("gpu compositor WGSL invalid: {e:?}"))?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gpu_compositor"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let tex = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let mut entries = vec![tex];
        let mut tex1 = tex;
        tex1.binding = 1;
        entries.push(tex1);
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gpu_compositor"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gpu_compositor"),
            bind_group_layouts: &[&bind_layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gpu_compositor"),
            layout: Some(&layout),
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
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            cache: None,
            multiview: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("gpu_compositor"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu_compositor uniforms"),
            size: core::mem::size_of::<GpuCompUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(Self {
            pipeline,
            bind_layout,
            sampler,
            uniform_buffer,
            targets: std::sync::Mutex::new(Vec::new()),
            layer_textures: std::sync::Mutex::new(Vec::new()),
            serial: std::sync::Mutex::new(()),
        })
    }

    fn take_targets(
        &self,
        gpu: &GpuContext,
        w: u32,
        h: u32,
    ) -> Result<DoubleBufferedTarget, GpuError> {
        if let Ok(mut pool) = self.targets.lock() {
            if let Some(pos) = pool.iter().position(|t| t.width() == w && t.height() == h) {
                return Ok(pool.swap_remove(pos));
            }
        }
        DoubleBufferedTarget::with_format(gpu, w, h, wgpu::TextureFormat::Rgba8Unorm)
    }

    fn put_targets(&self, t: DoubleBufferedTarget) {
        if let Ok(mut pool) = self.targets.lock() {
            if pool.len() < 4 {
                pool.push(t);
            }
        }
    }

    fn take_layer_texture(&self, gpu: &GpuContext, w: u32, h: u32) -> wgpu::Texture {
        if let Ok(mut pool) = self.layer_textures.lock() {
            if let Some(pos) = pool.iter().position(|(pw, ph, _)| *pw == w && *ph == h) {
                return pool.swap_remove(pos).2;
            }
        }
        gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("gpu_compositor layer"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    }

    fn put_layer_texture(&self, w: u32, h: u32, tex: wgpu::Texture) {
        if let Ok(mut pool) = self.layer_textures.lock() {
            if pool.len() < 32 {
                pool.push((w, h, tex));
            }
        }
    }

    /// Composite `layers` (painter's order) over `bg` at `width`x`height`.
    /// Returns straight-alpha RGBA8 pixels, row-major.
    pub fn composite(
        &self,
        gpu: &GpuContext,
        width: u32,
        height: u32,
        bg: [f32; 4],
        layers: &[GpuCompositeLayer<'_>],
    ) -> Result<Vec<u8>, GpuError> {
        let _serial = self.serial.lock().unwrap_or_else(|e| e.into_inner());
        let mut targets = self.take_targets(gpu, width.max(1), height.max(1))?;
        targets.read_target().clear(
            gpu,
            wgpu::Color {
                r: bg[0] as f64,
                g: bg[1] as f64,
                b: bg[2] as f64,
                a: bg[3] as f64,
            },
        );
        let device = gpu.device();
        let queue = gpu.queue();
        for layer in layers {
            if layer.width == 0 || layer.height == 0 || layer.pixels.is_empty() {
                continue;
            }
            let src_tex = self.take_layer_texture(gpu, layer.width, layer.height);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &src_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                layer.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(layer.width * 4),
                    rows_per_image: Some(layer.height),
                },
                wgpu::Extent3d {
                    width: layer.width,
                    height: layer.height,
                    depth_or_array_layers: 1,
                },
            );
            let uniforms = GpuCompUniforms {
                transform: layer.dst_to_src,
                opacity: layer.opacity.clamp(0.0, 1.0),
                blend: blend_id(layer.blend),
                dst_size: [width.max(1) as f32, height.max(1) as f32],
                pad: [0.0, 0.0, 0.0, 0.0],
            };
            queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
            let src_view = src_tex.create_view(&wgpu::TextureViewDescriptor::default());
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("gpu_compositor layer"),
                layout: &self.bind_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&src_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(targets.read_target().view()),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.uniform_buffer.as_entire_binding(),
                    },
                ],
            });
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gpu_compositor layer"),
            });
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("gpu_compositor layer"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: targets.write_target().view(),
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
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
            queue.submit(Some(encoder.finish()));
            targets.swap();
            self.put_layer_texture(layer.width, layer.height, src_tex);
        }
        let result = targets.read_active_to_cpu(gpu);
        self.put_targets(targets);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
        let mut v = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            v.extend_from_slice(&px);
        }
        v
    }

    fn at(img: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * w + x) * 4) as usize;
        [img[i], img[i + 1], img[i + 2], img[i + 3]]
    }

    const IDENTITY: [[f32; 4]; 3] = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];

    #[test]
    fn composite_normal_and_multiply_match_cpu_expectations() {
        let _guard = crate::lock_device_tests();
        let Ok(gpu) = GpuContext::new_headless() else {
            return;
        };
        let comp = GpuCompositor::new(&gpu).expect("compositor pipeline");
        let (w, h) = (32u32, 16u32);
        let red = solid(w, h, [255, 0, 0, 255]);
        let blue = solid(16, 16, [0, 0, 255, 255]);
        let layers = [
            GpuCompositeLayer {
                pixels: &red,
                width: w,
                height: h,
                dst_to_src: IDENTITY,
                opacity: 1.0,
                blend: BlendMode::Normal,
            },
            GpuCompositeLayer {
                pixels: &blue,
                width: 16,
                height: 16,
                // dst x in [0.25, 0.75] maps onto the blue layer.
                dst_to_src: [
                    [2.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [-0.5, 0.0, 1.0, 0.0],
                ],
                opacity: 1.0,
                blend: BlendMode::Multiply,
            },
        ];
        let out = comp
            .composite(&gpu, w, h, [0.0, 0.0, 0.0, 1.0], &layers)
            .expect("composite");
        assert_eq!(at(&out, w, 0, 0), [255, 0, 0, 255], "corner stays red");
        let mid = at(&out, w, 16, 8);
        assert!(
            mid[0] <= 3 && mid[1] <= 3 && mid[2] <= 3,
            "multiply red*blue is black, got {mid:?}"
        );
        let right = at(&out, w, 31, 8);
        assert_eq!(right, [255, 0, 0, 255], "outside the blue layer stays red");

        // Half-opacity Normal blends over the background.
        let green = solid(w, h, [0, 255, 0, 255]);
        let half = [GpuCompositeLayer {
            pixels: &green,
            width: w,
            height: h,
            dst_to_src: IDENTITY,
            opacity: 0.5,
            blend: BlendMode::Normal,
        }];
        let out2 = comp
            .composite(&gpu, w, h, [0.0, 0.0, 0.0, 1.0], &half)
            .expect("composite half");
        let c = at(&out2, w, 16, 8);
        assert!(
            c[0] <= 3 && (c[1] as i32 - 128).abs() <= 3 && c[2] <= 3,
            "half green over black, got {c:?}"
        );
    }
}
