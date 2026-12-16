//! macOS Genie minimize/restore GPU mesh warp renderer (`genie_warp.wgsl`).

use std::borrow::Cow;

use bytemuck::{Pod, Zeroable};

use crate::{GenieFrame, GpuContext};

/// Embedded WGSL source for the Genie Bezier mesh warp pipeline.
pub const GENIE_WARP_WGSL: &str = include_str!("../shaders/genie_warp.wgsl");

/// Total procedural mesh vertices (`24 * 32 * 6 = 4608`) matching `GRID_COLS * GRID_ROWS * 6`.
pub const GENIE_MESH_VERTEX_COUNT: u32 = 24 * 32 * 6;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct GenieViewport {
    resolution: [f32; 2],
    _pad: [f32; 2],
}

/// GPU renderer for smooth S-curve Bezier Genie minimize/restore animations.
pub struct GenieRenderer {
    pipeline: wgpu::RenderPipeline,
    frame_buf: wgpu::Buffer,
    viewport_buf: wgpu::Buffer,
    uniform_bg: wgpu::BindGroup,
    tex_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    window_tex: Option<wgpu::Texture>,
    window_bg: Option<wgpu::BindGroup>,
    window_size: (u32, u32),
}

impl GenieRenderer {
    /// Creates the Genie warp pipeline and uniform buffers on the shared `GpuContext`.
    pub fn new(gpu: &GpuContext, target_format: wgpu::TextureFormat) -> Self {
        let device = gpu.device();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("neux_genie_warp_shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(GENIE_WARP_WGSL)),
        });

        let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("neux_genie_uniform_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("neux_genie_tex_bgl"),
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
            label: Some("neux_genie_pipeline_layout"),
            bind_group_layouts: &[Some(&uniform_bgl), Some(&tex_bgl)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("neux_genie_warp_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_genie"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_genie"),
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

        let frame_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("neux_genie_frame_buf"),
            size: std::mem::size_of::<GenieFrame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let viewport_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("neux_genie_viewport_buf"),
            size: std::mem::size_of::<GenieViewport>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("neux_genie_uniform_bg"),
            layout: &uniform_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: viewport_buf.as_entire_binding(),
                },
            ],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("neux_genie_linear_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        Self {
            pipeline,
            frame_buf,
            viewport_buf,
            uniform_bg,
            tex_bgl,
            sampler,
            window_tex: None,
            window_bg: None,
            window_size: (0, 0),
        }
    }

    /// Uploads a BGRA8 snapshot of the window being minimized/restored.
    pub fn upload_window_bgra(
        &mut self,
        gpu: &GpuContext,
        width: u32,
        height: u32,
        bgra: &[u8],
    ) {
        self.upload_window_pixels(gpu, width, height, bgra, wgpu::TextureFormat::Bgra8Unorm);
    }

    /// Uploads an RGBA8 snapshot of the window being minimized/restored.
    pub fn upload_window_rgba(
        &mut self,
        gpu: &GpuContext,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        self.upload_window_pixels(gpu, width, height, rgba, wgpu::TextureFormat::Rgba8Unorm);
    }

    fn upload_window_pixels(
        &mut self,
        gpu: &GpuContext,
        width: u32,
        height: u32,
        pixels: &[u8],
        format: wgpu::TextureFormat,
    ) {
        let expected = (width as usize).saturating_mul(height as usize).saturating_mul(4);
        if width == 0 || height == 0 || pixels.len() < expected {
            return;
        }
        let tex = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("neux_genie_window_tex"),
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
        let bg = gpu.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("neux_genie_window_bg"),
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

        self.window_tex = Some(tex);
        self.window_bg = Some(bg);
        self.window_size = (width, height);
    }

    /// Drops the captured window snapshot texture once the Genie animation completes.
    pub fn release_window_texture(&mut self) {
        self.window_tex = None;
        self.window_bg = None;
        self.window_size = (0, 0);
    }

    pub fn has_window_texture(&self) -> bool {
        self.window_bg.is_some()
    }

    pub fn window_size(&self) -> (u32, u32) {
        self.window_size
    }

    /// Renders one Genie warp frame into `target`.
    pub fn render(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        frame: &GenieFrame,
        viewport_size: [f32; 2],
    ) {
        let Some(window_bg) = &self.window_bg else {
            return;
        };

        gpu.queue()
            .write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(frame));
        gpu.queue().write_buffer(
            &self.viewport_buf,
            0,
            bytemuck::bytes_of(&GenieViewport {
                resolution: viewport_size,
                _pad: [0.0, 0.0],
            }),
        );

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("neux_genie_warp_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.uniform_bg, &[]);
        pass.set_bind_group(1, window_bg, &[]);
        pass.draw(0..GENIE_MESH_VERTEX_COUNT, 0..1);
    }
}
