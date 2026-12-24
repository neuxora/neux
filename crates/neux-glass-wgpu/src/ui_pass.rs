//! Batched instanced UI quad renderer (`dock_ui.wgsl`) with a bounded texture bind-group cache
//! for crisp HiDPI app icons, album art, and text/glyph bitmaps.

use std::borrow::Cow;
use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};

use crate::{GpuContext, UiQuad};

/// Embedded WGSL source for the batched instanced UI renderer.
pub const DOCK_UI_WGSL: &str = include_str!("../shaders/dock_ui.wgsl");

/// Default maximum number of cached GPU icon/bitmap textures before LRU eviction.
pub const DEFAULT_MAX_CACHED_TEXTURES: usize = 256;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct UiViewport {
    resolution: [f32; 2],
    _pad: [f32; 2],
}

/// One draw batch targeting either solid/circle SDF quads (`texture_id == None`)
/// or quads sampling a cached texture (`texture_id == Some(id)`).
#[derive(Debug, Clone)]
pub struct UiDrawBatch {
    pub texture_id: Option<u64>,
    pub quads: Vec<UiQuad>,
}

impl UiDrawBatch {
    pub fn solid(quads: Vec<UiQuad>) -> Self {
        Self {
            texture_id: None,
            quads,
        }
    }

    pub fn textured(texture_id: u64, quads: Vec<UiQuad>) -> Self {
        Self {
            texture_id: Some(texture_id),
            quads,
        }
    }
}

struct CachedTexture {
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    width: u32,
    height: u32,
    last_used_tick: u64,
}

/// Instanced UI quad renderer with bounded LRU texture bind-group cache.
pub struct UiRenderer {
    pipeline: wgpu::RenderPipeline,
    viewport_buf: wgpu::Buffer,
    viewport_bg: wgpu::BindGroup,
    tex_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    _fallback_tex: wgpu::Texture,
    fallback_bg: wgpu::BindGroup,
    instance_buf: wgpu::Buffer,
    instance_capacity: usize,
    textures: HashMap<u64, CachedTexture>,
    max_cached_textures: usize,
    use_tick: u64,
}

impl UiRenderer {
    /// Creates a new `UiRenderer` for the given surface/target format.
    pub fn new(gpu: &GpuContext, target_format: wgpu::TextureFormat) -> Self {
        let device = gpu.device();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("neux_dock_ui_shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(DOCK_UI_WGSL)),
        });

        let viewport_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("neux_ui_viewport_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("neux_ui_tex_bgl"),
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
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("neux_ui_pipeline_layout"),
            bind_group_layouts: &[Some(&viewport_bgl), Some(&tex_bgl)],
            immediate_size: 0,
        });

        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<UiQuad>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                // pos: [f32; 2]
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x2,
                },
                // size: [f32; 2]
                wgpu::VertexAttribute {
                    offset: 8,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
                // uv_min: [f32; 2]
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x2,
                },
                // uv_max: [f32; 2]
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x2,
                },
                // color: [f32; 4]
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
                // corner_radius: f32
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32,
                },
                // border_width: f32
                wgpu::VertexAttribute {
                    offset: 52,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Float32,
                },
                // glow_strength: f32
                wgpu::VertexAttribute {
                    offset: 56,
                    shader_location: 7,
                    format: wgpu::VertexFormat::Float32,
                },
                // flags: u32
                wgpu::VertexAttribute {
                    offset: 60,
                    shader_location: 8,
                    format: wgpu::VertexFormat::Uint32,
                },
                // border_color: [f32; 4]
                wgpu::VertexAttribute {
                    offset: 64,
                    shader_location: 9,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("neux_dock_ui_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_ui"),
                buffers: &[Some(instance_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_ui"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let viewport_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("neux_ui_viewport_buf"),
            size: std::mem::size_of::<UiViewport>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let viewport_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("neux_ui_viewport_bg"),
            layout: &viewport_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: viewport_buf.as_entire_binding(),
            }],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("neux_ui_linear_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        // 1x1 opaque white fallback texture for solid/circle SDF batches
        let fallback_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("neux_ui_white_1x1"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        gpu.queue().write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &fallback_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[255u8, 255, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let fallback_view = fallback_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let fallback_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("neux_ui_fallback_bg"),
            layout: &tex_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&fallback_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let initial_cap = 256usize;
        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("neux_ui_instance_buf"),
            size: (initial_cap * std::mem::size_of::<UiQuad>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            viewport_buf,
            viewport_bg,
            tex_bgl,
            sampler,
            _fallback_tex: fallback_tex,
            fallback_bg,
            instance_buf,
            instance_capacity: initial_cap,
            textures: HashMap::new(),
            max_cached_textures: DEFAULT_MAX_CACHED_TEXTURES,
            use_tick: 0,
        }
    }

    /// Configures the maximum number of cached icon/bitmap textures.
    pub fn set_max_cached_textures(&mut self, max_textures: usize) {
        self.max_cached_textures = max_textures.max(16);
        self.evict_if_needed();
    }

    pub fn cached_texture_count(&self) -> usize {
        self.textures.len()
    }

    /// Whether `id` is cached. A hit counts as a use, so uploads later in the same frame evict
    /// older textures instead of this one.
    pub fn has_texture(&mut self, id: u64) -> bool {
        self.use_tick = self.use_tick.wrapping_add(1);
        match self.textures.get_mut(&id) {
            Some(entry) => {
                entry.last_used_tick = self.use_tick;
                true
            }
            None => false,
        }
    }

    /// Uploads or replaces a premultiplied RGBA8 texture in the bind-group cache.
    pub fn upload_texture_rgba(
        &mut self,
        gpu: &GpuContext,
        id: u64,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        self.upload_texture_with_format(
            gpu,
            id,
            width,
            height,
            rgba,
            wgpu::TextureFormat::Rgba8Unorm,
        );
    }

    /// Uploads or replaces a premultiplied BGRA8 texture (e.g., Win32 `IShellItemImageFactory`
    /// or WIC bitmaps) directly with zero CPU channel swizzle.
    pub fn upload_texture_bgra(
        &mut self,
        gpu: &GpuContext,
        id: u64,
        width: u32,
        height: u32,
        bgra: &[u8],
    ) {
        self.upload_texture_with_format(
            gpu,
            id,
            width,
            height,
            bgra,
            wgpu::TextureFormat::Bgra8Unorm,
        );
    }

    fn upload_texture_with_format(
        &mut self,
        gpu: &GpuContext,
        id: u64,
        width: u32,
        height: u32,
        pixels: &[u8],
        format: wgpu::TextureFormat,
    ) {
        let expected = (width as usize).saturating_mul(height as usize).saturating_mul(4);
        if width == 0 || height == 0 || pixels.len() < expected {
            return;
        }
        self.use_tick = self.use_tick.wrapping_add(1);

        let tex = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("neux_ui_cached_tex"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });

        gpu.queue().write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &pixels[..expected],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = gpu.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("neux_ui_cached_tex_bg"),
            layout: &self.tex_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        self.textures.insert(
            id,
            CachedTexture {
                _texture: tex,
                bind_group,
                width,
                height,
                last_used_tick: self.use_tick,
            },
        );
        self.evict_if_needed();
    }

    pub fn remove_texture(&mut self, id: u64) {
        self.textures.remove(&id);
    }

    /// Drops all cached textures to reclaim VRAM (e.g., on popup close or dock disable).
    pub fn clear_textures(&mut self) {
        self.textures.clear();
    }

    /// Returns cached `(width, height)` for a texture ID if present.
    pub fn texture_dimensions(&self, id: u64) -> Option<(u32, u32)> {
        self.textures.get(&id).map(|t| (t.width, t.height))
    }

    /// Renders a single slice of solid/circle `UiQuad` instances on top of `target` (LoadOp::Load).
    pub fn render_quads(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        viewport_size: [f32; 2],
        quads: &[UiQuad],
    ) {
        if quads.is_empty() {
            return;
        }
        let batch = UiDrawBatch::solid(quads.to_vec());
        self.render_batches(gpu, encoder, target, viewport_size, &[batch]);
    }

    /// Renders multiple ordered UI draw batches in a single render pass (LoadOp::Load),
    /// preserving back-to-front painter's order across solid shapes and textured icons.
    pub fn render_batches(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        viewport_size: [f32; 2],
        batches: &[UiDrawBatch],
    ) {
        let total_quads: usize = batches.iter().map(|b| b.quads.len()).sum();
        if total_quads == 0 {
            return;
        }

        if total_quads > self.instance_capacity {
            let new_cap = total_quads.next_power_of_two();
            self.instance_buf = gpu.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("neux_ui_instance_buf"),
                size: (new_cap * std::mem::size_of::<UiQuad>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.instance_capacity = new_cap;
        }

        // Flatten all quads into one contiguous GPU upload
        let mut flat = Vec::with_capacity(total_quads);
        let mut ranges: Vec<(Option<u64>, u32, u32)> = Vec::with_capacity(batches.len());
        let mut offset = 0u32;
        for batch in batches {
            if batch.quads.is_empty() {
                continue;
            }
            let count = batch.quads.len() as u32;
            flat.extend_from_slice(&batch.quads);
            ranges.push((batch.texture_id, offset, offset + count));
            offset += count;
            if let Some(id) = batch.texture_id {
                self.use_tick = self.use_tick.wrapping_add(1);
                if let Some(entry) = self.textures.get_mut(&id) {
                    entry.last_used_tick = self.use_tick;
                }
            }
        }

        gpu.queue().write_buffer(
            &self.viewport_buf,
            0,
            bytemuck::bytes_of(&UiViewport {
                resolution: viewport_size,
                _pad: [0.0, 0.0],
            }),
        );
        gpu.queue()
            .write_buffer(&self.instance_buf, 0, bytemuck::cast_slice(&flat));

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("neux_dock_ui_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.viewport_bg, &[]);
        pass.set_vertex_buffer(0, self.instance_buf.slice(..));

        for (tex_id, start, end) in ranges {
            let bg = tex_id
                .and_then(|id| self.textures.get(&id))
                .map(|c| &c.bind_group)
                .unwrap_or(&self.fallback_bg);
            pass.set_bind_group(1, bg, &[]);
            pass.draw(0..6, start..end);
        }
    }

    fn evict_if_needed(&mut self) {
        while self.textures.len() > self.max_cached_textures {
            let oldest = self
                .textures
                .iter()
                .min_by_key(|(_, entry)| entry.last_used_tick)
                .map(|(k, _)| *k);
            if let Some(key) = oldest {
                self.textures.remove(&key);
            } else {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_texture_survives_uploads_in_the_same_frame() {
        let Ok(gpu) = GpuContext::new() else {
            return;
        };
        let mut ui = UiRenderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm);
        ui.set_max_cached_textures(16);
        for id in 0..16 {
            ui.upload_texture_bgra(&gpu, id, 1, 1, &[255; 4]);
        }
        assert!(ui.has_texture(0));
        ui.upload_texture_bgra(&gpu, 16, 1, 1, &[255; 4]);
        assert!(ui.has_texture(0));
        assert!(!ui.has_texture(1));
    }
}
