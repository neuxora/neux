//! Dual-Kawase + 12-tap Gaussian blur pyramid and Liquid Glass composite renderer.

use std::borrow::Cow;

use bytemuck::{Pod, Zeroable};

use crate::{GlassExtendedParams, GlassParams, GpuContext};

/// Embedded WGSL source for the Liquid Glass blur and composite pipelines.
pub const LIQUID_GLASS_WGSL: &str = include_str!("../shaders/liquid_glass.wgsl");

/// Default Dual-Kawase crystal sample offset.
pub const KAWASE_CRYSTAL_OFFSET: f32 = 0.58;

/// Default Gaussian frost sigma.
pub const GAUSSIAN_FROST_SIGMA: f32 = 0.50;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct BlurUniforms {
    texel_size: [f32; 2],
    direction: [f32; 2],
    offset: f32,
    sigma: f32,
    _pad: [f32; 2],
}

struct BlurPyramid {
    width: u32,
    height: u32,
    sharp_tex: wgpu::Texture,
    _sharp_view: wgpu::TextureView,
    _half_tex: wgpu::Texture,
    half_view: wgpu::TextureView,
    _quarter_tex: wgpu::Texture,
    quarter_view: wgpu::TextureView,
    _blur_a_tex: wgpu::Texture,
    blur_a_view: wgpu::TextureView,
    _blur_b_tex: wgpu::Texture,
    blur_b_view: wgpu::TextureView,
    // Prebuilt bind groups for each pyramid stage (zero per-frame bind group allocations)
    bg_down1: wgpu::BindGroup,
    bg_down2: wgpu::BindGroup,
    bg_up1: wgpu::BindGroup,
    bg_up2: wgpu::BindGroup,
    bg_gauss_h: wgpu::BindGroup,
    bg_gauss_v: wgpu::BindGroup,
    composite_bg: wgpu::BindGroup,
    overlay_bg: wgpu::BindGroup,
    // Dedicated uniform buffers for each stage so all passes can be recorded in one encoder
    u_down1: wgpu::Buffer,
    u_down2: wgpu::Buffer,
    u_up1: wgpu::Buffer,
    u_up2: wgpu::Buffer,
    u_gauss_h: wgpu::Buffer,
    u_gauss_v: wgpu::Buffer,
}

/// GPU renderer for Neux's Liquid Glass blur pyramid and squircle composite pass.
pub struct GlassRenderer {
    format: wgpu::TextureFormat,
    kawase_down_pipeline: wgpu::RenderPipeline,
    kawase_up_pipeline: wgpu::RenderPipeline,
    gaussian_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,
    blur_bgl: wgpu::BindGroupLayout,
    composite_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    params_buf: wgpu::Buffer,
    extra_buf: wgpu::Buffer,
    overlay_params_buf: wgpu::Buffer,
    overlay_extra_buf: wgpu::Buffer,
    pyramid: Option<BlurPyramid>,
    blur_dirty: bool,
    last_frost: f32,
}

impl GlassRenderer {
    /// Creates all Liquid Glass pipelines and reusable uniform buffers on the shared `GpuContext`.
    pub fn new(gpu: &GpuContext, target_format: wgpu::TextureFormat) -> Self {
        let device = gpu.device();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("neux_liquid_glass_shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(LIQUID_GLASS_WGSL)),
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("neux_glass_linear_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let blur_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("neux_glass_blur_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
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
            ],
        });

        let composite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("neux_glass_composite_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let blur_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("neux_glass_blur_pl"),
            bind_group_layouts: &[Some(&blur_bgl)],
            immediate_size: 0,
        });

        let composite_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("neux_glass_composite_pl"),
            bind_group_layouts: &[Some(&composite_bgl)],
            immediate_size: 0,
        });

        let make_blur_pipeline = |label: &str, fs_entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&blur_pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_fullscreen"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs_entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Bgra8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        let kawase_down_pipeline = make_blur_pipeline("neux_kawase_down", "fs_kawase_down");
        let kawase_up_pipeline = make_blur_pipeline("neux_kawase_up", "fs_kawase_up");
        let gaussian_pipeline = make_blur_pipeline("neux_gaussian_frost", "fs_gaussian_blur");

        let composite_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("neux_glass_composite"),
            layout: Some(&composite_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_fullscreen"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_composite"),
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

        let uniform = |label: &str, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let params_buf = uniform("neux_glass_params_buf", std::mem::size_of::<GlassParams>());
        let extra_buf = uniform("neux_glass_extra_buf", std::mem::size_of::<GlassExtendedParams>());
        let overlay_params_buf =
            uniform("neux_glass_overlay_params_buf", std::mem::size_of::<GlassParams>());
        let overlay_extra_buf =
            uniform("neux_glass_overlay_extra_buf", std::mem::size_of::<GlassExtendedParams>());

        Self {
            format: target_format,
            kawase_down_pipeline,
            kawase_up_pipeline,
            gaussian_pipeline,
            composite_pipeline,
            blur_bgl,
            composite_bgl,
            sampler,
            params_buf,
            extra_buf,
            overlay_params_buf,
            overlay_extra_buf,
            pyramid: None,
            blur_dirty: true,
            last_frost: -1.0,
        }
    }

    pub fn target_format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Uploads a captured BGRA8 desktop backdrop and marks the blur pyramid dirty.
    pub fn upload_backdrop_bgra(
        &mut self,
        gpu: &GpuContext,
        width: u32,
        height: u32,
        bgra: &[u8],
    ) {
        if width == 0 || height == 0 || bgra.len() < (width as usize * height as usize * 4) {
            return;
        }
        self.ensure_pyramid(gpu, width, height);
        if let Some(pyr) = &self.pyramid {
            gpu.queue().write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &pyr.sharp_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &bgra[..(width as usize * height as usize * 4)],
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
            self.blur_dirty = true;
        }
    }

    /// Releases all backdrop and blur pyramid textures to reclaim VRAM when suspended/hidden.
    pub fn release_transient_textures(&mut self) {
        self.pyramid = None;
        self.blur_dirty = true;
    }

    /// Runs the 2-level Dual-Kawase + separable 12-tap Gaussian frost pyramid if `blur_dirty`
    /// is true or `frost` changed significantly. Skips all blur passes on unchanged frames!
    pub fn prepare_blur(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        frost: f32,
    ) {
        if (frost - self.last_frost).abs() > 0.01 {
            self.blur_dirty = true;
        }
        if !self.blur_dirty {
            return;
        }
        let Some(pyr) = &self.pyramid else {
            return;
        };

        let w = pyr.width.max(1) as f32;
        let h = pyr.height.max(1) as f32;
        let hw = (pyr.width / 2).max(1) as f32;
        let hh = (pyr.height / 2).max(1) as f32;
        let qw = (pyr.width / 4).max(1) as f32;
        let qh = (pyr.height / 4).max(1) as f32;

        let offset = KAWASE_CRYSTAL_OFFSET + frost.clamp(0.0, 1.0) * 0.42;
        let sigma = GAUSSIAN_FROST_SIGMA + frost.clamp(0.0, 1.0) * 0.35;

        let queue = gpu.queue();
        queue.write_buffer(
            &pyr.u_down1,
            0,
            bytemuck::bytes_of(&BlurUniforms {
                texel_size: [1.0 / w, 1.0 / h],
                direction: [0.0, 0.0],
                offset,
                sigma,
                _pad: [0.0, 0.0],
            }),
        );
        queue.write_buffer(
            &pyr.u_down2,
            0,
            bytemuck::bytes_of(&BlurUniforms {
                texel_size: [1.0 / hw, 1.0 / hh],
                direction: [0.0, 0.0],
                offset,
                sigma,
                _pad: [0.0, 0.0],
            }),
        );
        queue.write_buffer(
            &pyr.u_up1,
            0,
            bytemuck::bytes_of(&BlurUniforms {
                texel_size: [1.0 / qw, 1.0 / qh],
                direction: [0.0, 0.0],
                offset,
                sigma,
                _pad: [0.0, 0.0],
            }),
        );
        queue.write_buffer(
            &pyr.u_up2,
            0,
            bytemuck::bytes_of(&BlurUniforms {
                texel_size: [1.0 / hw, 1.0 / hh],
                direction: [0.0, 0.0],
                offset,
                sigma,
                _pad: [0.0, 0.0],
            }),
        );
        queue.write_buffer(
            &pyr.u_gauss_h,
            0,
            bytemuck::bytes_of(&BlurUniforms {
                texel_size: [1.0 / w, 1.0 / h],
                direction: [1.0, 0.0],
                offset: 0.75 + frost.clamp(0.0, 1.0) * 0.75,
                sigma,
                _pad: [0.0, 0.0],
            }),
        );
        queue.write_buffer(
            &pyr.u_gauss_v,
            0,
            bytemuck::bytes_of(&BlurUniforms {
                texel_size: [1.0 / w, 1.0 / h],
                direction: [0.0, 1.0],
                offset: 0.75 + frost.clamp(0.0, 1.0) * 0.75,
                sigma,
                _pad: [0.0, 0.0],
            }),
        );

        let run_stage = |enc: &mut wgpu::CommandEncoder,
                         label: &str,
                         pipeline: &wgpu::RenderPipeline,
                         bg: &wgpu::BindGroup,
                         dst: &wgpu::TextureView| {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..3, 0..1);
        };

        // 2-level Dual-Kawase down -> up -> separable 12-tap Gaussian H & V
        run_stage(
            encoder,
            "kawase_down_1",
            &self.kawase_down_pipeline,
            &pyr.bg_down1,
            &pyr.half_view,
        );
        run_stage(
            encoder,
            "kawase_down_2",
            &self.kawase_down_pipeline,
            &pyr.bg_down2,
            &pyr.quarter_view,
        );
        run_stage(
            encoder,
            "kawase_up_1",
            &self.kawase_up_pipeline,
            &pyr.bg_up1,
            &pyr.half_view,
        );
        run_stage(
            encoder,
            "kawase_up_2",
            &self.kawase_up_pipeline,
            &pyr.bg_up2,
            &pyr.blur_a_view,
        );
        run_stage(
            encoder,
            "gaussian_h",
            &self.gaussian_pipeline,
            &pyr.bg_gauss_h,
            &pyr.blur_b_view,
        );
        run_stage(
            encoder,
            "gaussian_v",
            &self.gaussian_pipeline,
            &pyr.bg_gauss_v,
            &pyr.blur_a_view,
        );

        self.blur_dirty = false;
        self.last_frost = frost;
    }

    /// Renders the Liquid Glass composite pass with default `GlassExtendedParams`.
    pub fn render(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        params: &GlassParams,
    ) {
        self.render_extended(gpu, encoder, target, params, &GlassExtendedParams::default());
    }

    /// Renders the Liquid Glass composite pass with full extended style controls
    /// (cursor velocity lean, 3-stop ambient sweep, hollow/matte mode, prism/sheen).
    pub fn render_extended(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        params: &GlassParams,
        extra: &GlassExtendedParams,
    ) {
        // Ensure a minimal 1x1 fallback pyramid exists even before the first desktop capture arrives,
        // seeded with a soft frosted neutral tone so the Liquid Glass capsule is immediately visible.
        if self.pyramid.is_none() {
            self.ensure_pyramid(gpu, 1, 1);
            if let Some(pyr) = &self.pyramid {
                let fallback_bgra: [u8; 4] = [44, 38, 34, 255];
                for tex in [&pyr.sharp_tex, &pyr._blur_a_tex] {
                    gpu.queue().write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: tex,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        &fallback_bgra,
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
                }
            }
            self.blur_dirty = false;
        }

        if matches!(extra.mode, crate::glass_mode::LIQUID | crate::glass_mode::LENS) {
            self.prepare_blur(gpu, encoder, params.frost);
        }

        gpu.queue()
            .write_buffer(&self.params_buf, 0, bytemuck::bytes_of(params));
        gpu.queue()
            .write_buffer(&self.extra_buf, 0, bytemuck::bytes_of(extra));

        let Some(pyr) = &self.pyramid else {
            return;
        };

        self.composite(encoder, target, &pyr.composite_bg, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
    }

    /// Draws a second glass panel over the one from [`Self::render_extended`] in the same frame,
    /// through the same backdrop and blur.
    pub fn render_overlay_panel(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        params: &GlassParams,
        extra: &GlassExtendedParams,
    ) {
        let Some(pyr) = &self.pyramid else {
            return;
        };
        gpu.queue()
            .write_buffer(&self.overlay_params_buf, 0, bytemuck::bytes_of(params));
        gpu.queue()
            .write_buffer(&self.overlay_extra_buf, 0, bytemuck::bytes_of(extra));
        self.composite(encoder, target, &pyr.overlay_bg, wgpu::LoadOp::Load);
    }

    fn composite(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        bind_group: &wgpu::BindGroup,
        load: wgpu::LoadOp<wgpu::Color>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("neux_glass_composite_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.composite_pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    fn ensure_pyramid(&mut self, gpu: &GpuContext, width: u32, height: u32) {
        if let Some(p) = &self.pyramid {
            if p.width == width && p.height == height {
                return;
            }
        }
        let device = gpu.device();
        let make_tex = |label: &str, w: u32, h: u32, extra_usage: wgpu::TextureUsages| {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: w.max(1),
                    height: h.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Bgra8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT
                    | extra_usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            (tex, view)
        };

        let (sharp_tex, sharp_view) =
            make_tex("neux_glass_sharp", width, height, wgpu::TextureUsages::COPY_DST);
        let (half_tex, half_view) = make_tex(
            "neux_glass_half",
            (width / 2).max(1),
            (height / 2).max(1),
            wgpu::TextureUsages::empty(),
        );
        let (quarter_tex, quarter_view) = make_tex(
            "neux_glass_quarter",
            (width / 4).max(1),
            (height / 4).max(1),
            wgpu::TextureUsages::empty(),
        );
        let (blur_a_tex, blur_a_view) = make_tex(
            "neux_glass_blur_a",
            width,
            height,
            wgpu::TextureUsages::COPY_DST,
        );
        let (blur_b_tex, blur_b_view) = make_tex(
            "neux_glass_blur_b",
            width,
            height,
            wgpu::TextureUsages::empty(),
        );

        let make_u = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<BlurUniforms>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };

        let u_down1 = make_u("u_down1");
        let u_down2 = make_u("u_down2");
        let u_up1 = make_u("u_up1");
        let u_up2 = make_u("u_up2");
        let u_gauss_h = make_u("u_gauss_h");
        let u_gauss_v = make_u("u_gauss_v");

        let make_blur_bg = |label: &str, u_buf: &wgpu::Buffer, src: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &self.blur_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: u_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(src),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        };

        let bg_down1 = make_blur_bg("bg_down1", &u_down1, &sharp_view);
        let bg_down2 = make_blur_bg("bg_down2", &u_down2, &half_view);
        let bg_up1 = make_blur_bg("bg_up1", &u_up1, &quarter_view);
        let bg_up2 = make_blur_bg("bg_up2", &u_up2, &half_view);
        let bg_gauss_h = make_blur_bg("bg_gauss_h", &u_gauss_h, &blur_a_view);
        let bg_gauss_v = make_blur_bg("bg_gauss_v", &u_gauss_v, &blur_b_view);

        let make_composite_bg = |params: &wgpu::Buffer, extra: &wgpu::Buffer| device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("neux_glass_composite_bg"),
            layout: &self.composite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: extra.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&sharp_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&blur_a_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let composite_bg = make_composite_bg(&self.params_buf, &self.extra_buf);
        let overlay_bg = make_composite_bg(&self.overlay_params_buf, &self.overlay_extra_buf);

        self.pyramid = Some(BlurPyramid {
            width,
            height,
            sharp_tex,
            _sharp_view: sharp_view,
            _half_tex: half_tex,
            half_view,
            _quarter_tex: quarter_tex,
            quarter_view,
            _blur_a_tex: blur_a_tex,
            blur_a_view,
            _blur_b_tex: blur_b_tex,
            blur_b_view,
            bg_down1,
            bg_down2,
            bg_up1,
            bg_up2,
            bg_gauss_h,
            bg_gauss_v,
            composite_bg,
            overlay_bg,
            u_down1,
            u_down2,
            u_up1,
            u_up2,
            u_gauss_h,
            u_gauss_v,
        });
    }
}
