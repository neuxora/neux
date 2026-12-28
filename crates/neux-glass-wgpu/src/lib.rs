//! Clean-room `wgpu` + WGSL Liquid Glass, UI quad, and Genie warp engine for Neux Dock.

pub mod capture;
pub mod genie_pass;
pub mod glass_pass;
pub mod snapshot;
pub mod ui_pass;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

use bytemuck::{Pod, Zeroable};

pub use capture::{
    exclude_window_from_capture, set_window_exclude_from_capture, CaptureOutcome, CaptureRect,
    DesktopCapture, FIRST_FRAME_TIMEOUT_MS, SUBSEQUENT_FRAME_TIMEOUT_MS,
};
pub use genie_pass::{GenieRenderer, GENIE_MESH_VERTEX_COUNT, GENIE_WARP_WGSL};
pub use glass_pass::{
    GlassRenderer, GAUSSIAN_FROST_SIGMA, KAWASE_CRYSTAL_OFFSET, LIQUID_GLASS_WGSL,
};
pub use snapshot::{
    render_to_rgba,
    encode_rgba_png, render_frame_to_png, render_frame_to_rgba, write_rgba_png, SnapshotOptions,
};
pub use ui_pass::{UiDrawBatch, UiRenderer, DEFAULT_MAX_CACHED_TEXTURES, DOCK_UI_WGSL};

/// Error type for GPU initialization, capture, and rendering passes.
#[derive(Debug, Clone)]
pub enum GlassError {
    NoAdapter,
    DeviceRequest(String),
    Surface(String),
    Capture(String),
    Shader(String),
}

impl fmt::Display for GlassError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter => write!(f, "no compatible GPU adapter found"),
            Self::DeviceRequest(msg) => write!(f, "failed to request wgpu device: {msg}"),
            Self::Surface(msg) => write!(f, "wgpu surface error: {msg}"),
            Self::Capture(msg) => write!(f, "desktop capture error: {msg}"),
            Self::Shader(msg) => write!(f, "shader pipeline error: {msg}"),
        }
    }
}

impl std::error::Error for GlassError {}

struct ThreadWaker(std::thread::Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on_gpu<F: Future>(fut: F) -> F::Output {
    let mut fut = Box::pin(fut);
    let waker = Waker::from(Arc::new(ThreadWaker(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    loop {
        match Pin::as_mut(&mut fut).poll(&mut cx) {
            Poll::Ready(val) => return val,
            Poll::Pending => std::thread::park(),
        }
    }
}

/// Owns a `wgpu::Surface<'static>` backed by `wgpu 31`'s native DX12 DirectComposition
/// presentation path (`Dx12SwapchainKind::DxgiFromVisual`) for true per-pixel
/// `CompositeAlphaMode::PreMultiplied` transparency on Windows DX12.
///
/// `wgpu-hal` creates and manages the `IDCompositionDevice` + `IDCompositionTarget` +
/// `IDCompositionVisual` + `CreateSwapChainForComposition` + `Commit` lifecycle internally.
pub struct DCompSurfaceHost {
    surface: wgpu::Surface<'static>,
    uses_dcomp: bool,
}

impl DCompSurfaceHost {
    /// Returns the underlying `wgpu::Surface<'static>` for rendering and presenting frames.
    pub fn surface(&self) -> &wgpu::Surface<'static> {
        &self.surface
    }

    /// Returns `true` if this host supports `CompositeAlphaMode::PreMultiplied` via
    /// DirectComposition (`Dx12SwapchainKind::DxgiFromVisual`).
    pub fn uses_direct_composition(&self) -> bool {
        self.uses_dcomp
    }

    /// The next frame to draw, or `None` when there is none now and this one has to be skipped.
    pub fn acquire(
        &self,
        gpu: &GpuContext,
        config: &wgpu::SurfaceConfiguration,
    ) -> Option<wgpu::SurfaceTexture> {
        use wgpu::CurrentSurfaceTexture::{Lost, Outdated, Suboptimal, Success};
        match self.surface.get_current_texture() {
            Success(frame) | Suboptimal(frame) => return Some(frame),
            Lost | Outdated => self.surface.configure(&gpu.device, config),
            _ => {}
        }
        // The skipped frame does not submit what was uploaded for it, so that would pile up.
        gpu.trim();
        None
    }

    /// Configures the underlying `wgpu::Surface` for mandatory premultiplied transparent
    /// composition at `(width, height)`.
    pub fn configure(
        &self,
        gpu: &GpuContext,
        width: u32,
        height: u32,
    ) -> Result<wgpu::SurfaceConfiguration, GlassError> {
        gpu.configure_surface(&self.surface, width, height)
    }
}

/// Single shared `wgpu` GPU context reused across all dock monitors, popups, and flyouts.
pub struct GpuContext {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl GpuContext {
    /// Initializes a shared `GpuContext` asynchronously.
    /// On Windows, uses DX12 with `Dx12SwapchainKind::DxgiFromVisual` and `Dx12Compiler::Fxc`
    /// so every HWND surface uses DirectComposition with true `PreMultiplied` per-pixel alpha.
    pub async fn new_async() -> Result<Self, GlassError> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        #[cfg(windows)]
        {
            desc.backends = wgpu::Backends::DX12;
            desc.backend_options.dx12.presentation_system =
                wgpu::Dx12SwapchainKind::DxgiFromVisual;
            desc.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
        }
        #[cfg(not(windows))]
        {
            desc.backends = wgpu::Backends::METAL | wgpu::Backends::VULKAN;
        }

        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: false,
                ..Default::default()
            })
            .await
            .map_err(|_| GlassError::NoAdapter)?;

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("neux_shared_gpu_device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits {
                    // DX12 allocates this many 32-byte descriptors up front; the 1M default is a
                    // 30 MB block. Every texture and uniform we bind takes one.
                    max_non_sampler_bindings: 16_384,
                    ..wgpu::Limits::default().using_resolution(adapter.limits())
                },
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            })
            .await
            .map_err(|e| GlassError::DeviceRequest(e.to_string()))?;

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
        })
    }

    /// Initializes a shared `GpuContext` synchronously (suitable for the dedicated dock render thread).
    pub fn new() -> Result<Self, GlassError> {
        block_on_gpu(Self::new_async())
    }

    /// Construct a `GpuContext` from already-initialized `wgpu` handles.
    pub fn from_parts(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
    ) -> Self {
        Self {
            instance,
            adapter,
            device,
            queue,
        }
    }

    pub fn instance(&self) -> &wgpu::Instance {
        &self.instance
    }

    pub fn adapter(&self) -> &wgpu::Adapter {
        &self.adapter
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Creates a `wgpu::Surface<'static>` bound to a Win32 HWND.
    ///
    /// # Safety
    /// The caller must ensure `hwnd` remains alive for at least as long as the returned `Surface`.
    #[cfg(windows)]
    pub unsafe fn create_surface_for_hwnd(
        &self,
        hwnd: isize,
    ) -> Result<wgpu::Surface<'static>, GlassError> {
        use core::num::NonZeroIsize;
        use raw_window_handle::{
            RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle,
        };

        let non_zero = NonZeroIsize::new(hwnd)
            .ok_or_else(|| GlassError::Surface("cannot create surface for null HWND".into()))?;
        let mut win_handle = Win32WindowHandle::new(non_zero);
        let hinst = unsafe {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, GWLP_HINSTANCE};
            GetWindowLongPtrW(HWND(hwnd as *mut core::ffi::c_void), GWLP_HINSTANCE)
        };
        win_handle.hinstance = NonZeroIsize::new(hinst);
        let disp_handle = WindowsDisplayHandle::new();

        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(RawDisplayHandle::Windows(disp_handle)),
            raw_window_handle: RawWindowHandle::Win32(win_handle),
        };

        self.instance
            .create_surface_unsafe(target)
            .map_err(|e| GlassError::Surface(e.to_string()))
    }

    #[cfg(not(windows))]
    pub unsafe fn create_surface_for_hwnd(
        &self,
        _hwnd: isize,
    ) -> Result<wgpu::Surface<'static>, GlassError> {
        Err(GlassError::Surface(
            "create_surface_for_hwnd is only supported on Windows".into(),
        ))
    }

    /// Configures a `wgpu::Surface` for mandatory premultiplied transparent composition at `(width, height)`.
    ///
    /// Returns `Err(GlassError::Surface(...))` if `CompositeAlphaMode::PreMultiplied` is not
    /// supported by the surface so the dock never silently falls back to an opaque black HWND swapchain.
    pub fn configure_surface(
        &self,
        surface: &wgpu::Surface<'_>,
        width: u32,
        height: u32,
    ) -> Result<wgpu::SurfaceConfiguration, GlassError> {
        let caps = surface.get_capabilities(&self.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| *f == wgpu::TextureFormat::Bgra8Unorm)
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| GlassError::Surface("surface reported no supported formats".into()))?;

        if !caps
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::PreMultiplied)
        {
            return Err(GlassError::Surface(format!(
                "surface does not support CompositeAlphaMode::PreMultiplied (reported: {:?})",
                caps.alpha_modes
            )));
        }

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 1,
            alpha_mode: wgpu::CompositeAlphaMode::PreMultiplied,
            view_formats: vec![],
        };
        surface.configure(&self.device, &config);
        Ok(config)
    }

    /// Creates a `DCompSurfaceHost` bound to a Win32 HWND via `wgpu 31`'s
    /// `Dx12SwapchainKind::DxgiFromVisual` (`SurfaceTargetUnsafe::RawHandle` ->
    /// `SurfaceTarget::VisualFromWndHandle` -> DirectComposition visual + swapchain).
    ///
    /// # Safety
    /// The caller must ensure `hwnd` remains alive for at least as long as the returned host.
    #[cfg(windows)]
    pub unsafe fn create_dcomp_surface_for_hwnd(
        &self,
        hwnd: isize,
    ) -> Result<DCompSurfaceHost, GlassError> {
        let surface = self.create_surface_for_hwnd(hwnd)?;
        let caps = surface.get_capabilities(&self.adapter);
        let uses_dcomp = caps
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::PreMultiplied);
        if !uses_dcomp {
            return Err(GlassError::Surface(format!(
                "DirectComposition visual surface for HWND did not expose CompositeAlphaMode::PreMultiplied (reported: {:?})",
                caps.alpha_modes
            )));
        }
        Ok(DCompSurfaceHost {
            surface,
            uses_dcomp,
        })
    }

    /// Creates a `DCompSurfaceHost` for a Win32 HWND.
    ///
    /// With `wgpu 31` `Dx12SwapchainKind::DxgiFromVisual`, `wgpu-hal` owns the DirectComposition
    /// target creation internally, so `_topmost` is accepted for API compatibility and delegated
    /// to [`Self::create_dcomp_surface_for_hwnd`].
    ///
    /// # Safety
    /// The caller must ensure `hwnd` remains alive for at least as long as the returned host.
    #[cfg(windows)]
    pub unsafe fn create_dcomp_surface_for_hwnd_z(
        &self,
        hwnd: isize,
        _topmost: bool,
    ) -> Result<DCompSurfaceHost, GlassError> {
        self.create_dcomp_surface_for_hwnd(hwnd)
    }

    #[cfg(not(windows))]
    pub unsafe fn create_dcomp_surface_for_hwnd(
        &self,
        _hwnd: isize,
    ) -> Result<DCompSurfaceHost, GlassError> {
        Err(GlassError::Surface(
            "create_dcomp_surface_for_hwnd is only supported on Windows".into(),
        ))
    }

    /// Renders a complete frame (`GlassRenderer` + `UiRenderer` batches) into an offscreen
    /// GPU texture and returns straight-alpha RGBA8 pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn render_frame_to_rgba(
        &self,
        width: u32,
        height: u32,
        glass: &mut GlassRenderer,
        glass_params: &GlassParams,
        glass_extra: &GlassExtendedParams,
        ui: &mut UiRenderer,
        ui_batches: &[UiDrawBatch],
        options: SnapshotOptions,
    ) -> Result<Vec<u8>, GlassError> {
        snapshot::render_frame_to_rgba(
            self,
            width,
            height,
            glass,
            glass_params,
            glass_extra,
            ui,
            ui_batches,
            options,
        )
    }

    /// Renders a complete frame (`GlassRenderer` + `UiRenderer` batches) into an offscreen
    /// GPU texture and saves it as a standard RGBA8 PNG file at `path`.
    #[allow(clippy::too_many_arguments)]
    pub fn render_frame_to_png(
        &self,
        path: impl AsRef<std::path::Path>,
        width: u32,
        height: u32,
        glass: &mut GlassRenderer,
        glass_params: &GlassParams,
        glass_extra: &GlassExtendedParams,
        ui: &mut UiRenderer,
        ui_batches: &[UiDrawBatch],
        options: SnapshotOptions,
    ) -> Result<(), GlassError> {
        snapshot::render_frame_to_png(
            self,
            path,
            width,
            height,
            glass,
            glass_params,
            glass_extra,
            ui,
            ui_batches,
            options,
        )
    }

    /// Free staging and other transient memory the GPU is done with. Uploads keep theirs until a
    /// submit, so this submits those that still wait for one.
    pub fn trim(&self) {
        self.queue.submit([]);
        let _ = self.device.poll(wgpu::PollType::Poll);
    }
}

/// Composite rendering modes for `GlassExtendedParams::mode`.
pub mod glass_mode {
    /// Full refractive frosted Liquid Glass with meniscus bevel, prism dispersion, and caustics.
    pub const LIQUID: u32 = 0;
    /// Transparent interior with a crisp anti-aliased squircle hairline rim.
    pub const HOLLOW_HAIRLINE: u32 = 1;
    /// Opaque/translucent studio matte surface (skips backdrop capture & blur).
    pub const SOLID_MATTE: u32 = 2;
    /// iOS-style glass whose curved edge bends the backdrop like a real lens.
    pub const LENS: u32 = 3;
}

/// Uniform buffer payload for `liquid_glass.wgsl` (16-byte aligned, 112 bytes total).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct GlassParams {
    pub resolution: [f32; 2],
    pub rect_origin: [f32; 2],
    pub rect_size: [f32; 2],
    pub corner_radius: f32,
    pub frost: f32,
    pub refraction: f32,
    pub clarity: f32,
    pub rim_intensity: f32,
    pub vibrancy: f32,
    pub opacity: f32,
    pub time: f32,
    pub audio_level: f32,
    pub shadow_strength: f32,
    pub tint_rgba: [f32; 4],
    pub accent_rgba: [f32; 4],
    pub cursor_pos: [f32; 2],
    pub _pad: [f32; 2],
}

impl Default for GlassParams {
    fn default() -> Self {
        Self {
            resolution: [1920.0, 128.0],
            rect_origin: [640.0, 24.0],
            rect_size: [640.0, 64.0],
            corner_radius: 22.0,
            frost: 0.65,
            refraction: 0.45,
            clarity: 0.72,
            rim_intensity: 0.55,
            vibrancy: 0.60,
            opacity: 0.86,
            time: 0.0,
            audio_level: 0.0,
            shadow_strength: 0.45,
            tint_rgba: [0.12, 0.14, 0.18, 0.42],
            accent_rgba: [0.35, 0.78, 0.98, 0.85],
            cursor_pos: [-1000.0, -1000.0],
            _pad: [0.0, 0.0],
        }
    }
}

/// Extended uniform payload for `liquid_glass.wgsl` (16-byte aligned, 80 bytes total):
/// cursor velocity lean, 3-stop ambient color sweep, mode selector, prism/sheen/inner-line tuning.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct GlassExtendedParams {
    pub cursor_velocity: [f32; 2],
    pub mode: u32,
    pub ambient_strength: f32,
    pub ambient_stop0: [f32; 4],
    pub ambient_stop1: [f32; 4],
    pub ambient_stop2: [f32; 4],
    pub refraction_band: f32,
    pub prism_strength: f32,
    pub sheen_strength: f32,
    pub inner_line_strength: f32,
}

impl Default for GlassExtendedParams {
    fn default() -> Self {
        Self {
            cursor_velocity: [0.0, 0.0],
            mode: glass_mode::LIQUID,
            ambient_strength: 0.0,
            ambient_stop0: [0.22, 0.52, 0.96, 1.0],
            ambient_stop1: [0.58, 0.36, 0.92, 1.0],
            ambient_stop2: [0.18, 0.78, 0.86, 1.0],
            refraction_band: 18.0,
            prism_strength: 0.55,
            sheen_strength: 0.72,
            inner_line_strength: 0.38,
        }
    }
}

/// Bitflags for `UiQuad::flags`.
pub mod quad_flags {
    pub const SOLID: u32 = 0;
    pub const TEXTURED: u32 = 1 << 0;
    pub const GLOSSY_SHEEN: u32 = 1 << 1;
    pub const SDF_CIRCLE: u32 = 1 << 2;
    /// The border is a glass edge lit from the upper left instead of an even stroke.
    pub const GLASS_RIM: u32 = 1 << 3;
}

/// Instanced UI quad payload for `dock_ui.wgsl` (16-byte aligned, 80 bytes total).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct UiQuad {
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
    pub color: [f32; 4],
    pub corner_radius: f32,
    pub border_width: f32,
    pub glow_strength: f32,
    pub flags: u32,
    pub border_color: [f32; 4],
}

impl Default for UiQuad {
    fn default() -> Self {
        Self {
            pos: [0.0, 0.0],
            size: [0.0, 0.0],
            uv_min: [0.0, 0.0],
            uv_max: [1.0, 1.0],
            color: [1.0, 1.0, 1.0, 1.0],
            corner_radius: 0.0,
            border_width: 0.0,
            glow_strength: 0.0,
            flags: quad_flags::SOLID,
            border_color: [0.0, 0.0, 0.0, 0.0],
        }
    }
}

impl UiQuad {
    pub fn solid(pos: [f32; 2], size: [f32; 2], color: [f32; 4], corner_radius: f32) -> Self {
        Self {
            pos,
            size,
            color,
            corner_radius,
            flags: quad_flags::SOLID,
            ..Self::default()
        }
    }

    pub fn circle(center: [f32; 2], diameter: f32, color: [f32; 4]) -> Self {
        let r = diameter * 0.5;
        Self {
            pos: [center[0] - r, center[1] - r],
            size: [diameter, diameter],
            color,
            corner_radius: r,
            flags: quad_flags::SDF_CIRCLE,
            ..Self::default()
        }
    }

    pub fn textured(
        pos: [f32; 2],
        size: [f32; 2],
        uv_min: [f32; 2],
        uv_max: [f32; 2],
        corner_radius: f32,
    ) -> Self {
        Self {
            pos,
            size,
            uv_min,
            uv_max,
            corner_radius,
            flags: quad_flags::TEXTURED,
            ..Self::default()
        }
    }

    pub fn textured_tinted(
        pos: [f32; 2],
        size: [f32; 2],
        uv_min: [f32; 2],
        uv_max: [f32; 2],
        color: [f32; 4],
        corner_radius: f32,
    ) -> Self {
        Self {
            pos,
            size,
            uv_min,
            uv_max,
            color,
            corner_radius,
            flags: quad_flags::TEXTURED,
            ..Self::default()
        }
    }

    pub fn with_tint(mut self, color: [f32; 4]) -> Self {
        self.color = color;
        self
    }

    pub fn with_glossy_sheen(mut self) -> Self {
        self.flags |= quad_flags::GLOSSY_SHEEN;
        self
    }

    pub fn with_border(mut self, width: f32, color: [f32; 4]) -> Self {
        self.border_width = width;
        self.border_color = color;
        self
    }

    pub fn with_glow(mut self, strength: f32) -> Self {
        self.glow_strength = strength;
        self
    }
}

/// Uniform buffer payload for `genie_warp.wgsl` (16-byte aligned, 48 bytes total).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct GenieFrame {
    /// Animation progress in `0.0..=1.0` (0 = full window, 1 = tucked into dock icon).
    pub progress: f32,
    /// `+1.0` for minimize, `-1.0` for restore.
    pub direction: f32,
    /// Dock edge index: `0` = Bottom, `1` = Top, `2` = Left, `3` = Right.
    pub dock_edge: u32,
    pub _pad0: u32,
    /// Source window rectangle `[x, y, width, height]` in logical pixels.
    pub source_rect: [f32; 4],
    /// Target dock icon rectangle `[x, y, width, height]` in logical pixels.
    pub target_rect: [f32; 4],
}

impl Default for GenieFrame {
    fn default() -> Self {
        Self {
            progress: 0.0,
            direction: 1.0,
            dock_edge: 0,
            _pad0: 0,
            source_rect: [0.0, 0.0, 800.0, 600.0],
            target_rect: [920.0, 1020.0, 56.0, 56.0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    fn validate_wgsl(name: &str, source: &str, expected_entries: &[&str]) {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|err| panic!("WGSL parse failed for {name}:\n{}", err.emit_to_string(source)));
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        );
        validator
            .validate(&module)
            .unwrap_or_else(|err| panic!("WGSL validation failed for {name}: {err:?}"));

        let entry_names: Vec<&str> = module.entry_points.iter().map(|e| e.name.as_str()).collect();
        for expected in expected_entries {
            assert!(
                entry_names.contains(expected),
                "{name} missing entry point `{expected}`; found {entry_names:?}"
            );
        }
    }

    #[test]
    fn gpu_uniform_structs_are_16_byte_aligned() {
        assert_eq!(size_of::<GlassParams>(), 112);
        assert_eq!(size_of::<GlassParams>() % 16, 0);
        assert_eq!(size_of::<GlassExtendedParams>(), 80);
        assert_eq!(size_of::<GlassExtendedParams>() % 16, 0);
        assert_eq!(size_of::<UiQuad>(), 80);
        assert_eq!(size_of::<UiQuad>() % 16, 0);
        assert_eq!(size_of::<GenieFrame>(), 48);
        assert_eq!(size_of::<GenieFrame>() % 16, 0);
    }

    #[test]
    fn liquid_glass_wgsl_parses_and_validates() {
        validate_wgsl(
            "liquid_glass.wgsl",
            LIQUID_GLASS_WGSL,
            &[
                "vs_fullscreen",
                "fs_kawase_down",
                "fs_kawase_up",
                "fs_gaussian_blur",
                "fs_composite",
            ],
        );
    }

    #[test]
    fn dock_ui_wgsl_parses_and_validates() {
        validate_wgsl("dock_ui.wgsl", DOCK_UI_WGSL, &["vs_ui", "fs_ui"]);
    }

    #[test]
    fn genie_warp_wgsl_parses_and_validates() {
        validate_wgsl("genie_warp.wgsl", GENIE_WARP_WGSL, &["vs_genie", "fs_genie"]);
    }

    #[test]
    fn ui_quad_builders_set_expected_flags() {
        let q = UiQuad::circle([100.0, 50.0], 8.0, [1.0, 1.0, 1.0, 1.0])
            .with_glossy_sheen()
            .with_border(1.0, [0.5, 0.8, 1.0, 0.9])
            .with_glow(0.6);
        assert_eq!(q.pos, [96.0, 46.0]);
        assert_eq!(q.size, [8.0, 8.0]);
        assert_ne!(q.flags & quad_flags::SDF_CIRCLE, 0);
        assert_ne!(q.flags & quad_flags::GLOSSY_SHEEN, 0);
        assert_eq!(q.border_width, 1.0);
        assert_eq!(q.glow_strength, 0.6);

        let tinted = UiQuad::textured_tinted(
            [10.0, 20.0],
            [32.0, 32.0],
            [0.0, 0.0],
            [1.0, 1.0],
            [0.8, 0.9, 1.0, 0.75],
            8.0,
        );
        assert_ne!(tinted.flags & quad_flags::TEXTURED, 0);
        assert_eq!(tinted.color, [0.8, 0.9, 1.0, 0.75]);
        assert_eq!(tinted.corner_radius, 8.0);

        let retinted = UiQuad::textured([0.0, 0.0], [16.0, 16.0], [0.0, 0.0], [1.0, 1.0], 4.0)
            .with_tint([1.0, 0.5, 0.25, 0.5]);
        assert_eq!(retinted.color, [1.0, 0.5, 0.25, 0.5]);
    }

    #[test]
    fn trim_frees_uploads_that_no_frame_submitted() {
        let Ok(gpu) = GpuContext::new() else {
            return;
        };
        let held = || gpu.device().generate_allocator_report().map_or(0, |r| r.total_allocated_bytes);
        let mut glass = GlassRenderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm);
        let px = vec![128u8; 1024 * 256 * 4];
        glass.upload_backdrop_bgra(&gpu, 1024, 256, &px);
        gpu.trim();
        let before = held();
        for _ in 0..40 {
            glass.upload_backdrop_bgra(&gpu, 1024, 256, &px);
            gpu.trim();
        }
        // Wait for the GPU, which is slow on machines without one. This submits nothing itself.
        gpu.device().poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let grown = held().saturating_sub(before) / px.len() as u64;
        assert!(grown < 20, "{grown} of 40 uploads are still in memory");
    }
}
