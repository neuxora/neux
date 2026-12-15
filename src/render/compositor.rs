//! Native Win32 + D3D11 + Direct2D + DirectWrite + DirectComposition + WinRT HostBackdropBrush compositor.
//! Zero WebView2, zero Tauri — 100% GPU-accelerated native rendering with dynamic `SetWindowRgn` click-through.

use crate::render::tokens::{
    CANVAS_LOGICAL_H, CANVAS_LOGICAL_W, CLASSIC_EAR_RADIUS, MAX_ACTIVE_LOGICAL_H,
    MAX_ACTIVE_LOGICAL_W,
};

/// Active logical pill rectangle inside the `740 x 320` logical canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillRect {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub corner_radius: f32,
    pub classic_attached: bool,
}

impl PillRect {
    /// Center a pill horizontally inside the `740` logical canvas at `top_offset`.
    pub fn centered(
        width: f32,
        height: f32,
        corner_radius: f32,
        top_offset: f32,
        classic_attached: bool,
    ) -> Self {
        let clamped_w = width.clamp(60.0, MAX_ACTIVE_LOGICAL_W);
        let clamped_h = height.clamp(20.0, MAX_ACTIVE_LOGICAL_H);
        let left = (CANVAS_LOGICAL_W - clamped_w) * 0.5;
        let top = if classic_attached { 0.0 } else { top_offset };
        Self {
            left,
            top,
            width: clamped_w,
            height: clamped_h,
            corner_radius: corner_radius.min(clamped_h * 0.5),
            classic_attached,
        }
    }

    pub fn right(&self) -> f32 {
        self.left + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.top + self.height
    }

    /// Hit-test a logical point against this pill rect.
    pub fn contains_logical(&self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right() && y >= self.top && y <= self.bottom()
    }

    /// Compute physical `SetWindowRgn` bounding box `(left, top, right, bottom)` clamped to Nusa's `704x318` active limit.
    pub fn physical_rgn_rect(&self, effective_scale: f32) -> (i32, i32, i32, i32) {
        let ear_pad = if self.classic_attached {
            CLASSIC_EAR_RADIUS + 2.0
        } else {
            2.0
        };
        let min_left = (CANVAS_LOGICAL_W - MAX_ACTIVE_LOGICAL_W) * 0.5;
        let max_right = min_left + MAX_ACTIVE_LOGICAL_W;
        let left_l = (self.left - ear_pad).max(min_left);
        let right_l = (self.right() + ear_pad).min(max_right);
        let top_l = (self.top - 1.0).max(0.0);
        let bottom_l = (self.bottom() + 4.0).min(MAX_ACTIVE_LOGICAL_H).min(CANVAS_LOGICAL_H);

        (
            (left_l * effective_scale).floor() as i32,
            (top_l * effective_scale).floor() as i32,
            (right_l * effective_scale).ceil() as i32,
            (bottom_l * effective_scale).ceil() as i32,
        )
    }
}

/// Convert the 32-bit bottom-up BMP produced by shelf icon extraction into top-down premultiplied
/// BGRA `(width, height, pixels)`. Icons without an alpha channel get opaque alpha where drawn.
pub fn icon_bmp_to_pbgra(bmp: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let rd32 = |o: usize| bmp.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let off = rd32(10)? as usize;
    let (w, h) = (rd32(18)? as i32, rd32(22)? as i32);
    if w <= 0 || h <= 0 || bmp.get(28..30)? != [32, 0] {
        return None;
    }
    let (w, h) = (w as usize, h as usize);
    let px = bmp.get(off..off + w * h * 4)?;
    let no_alpha = px.chunks_exact(4).all(|p| p[3] == 0);
    let mut out = Vec::with_capacity(px.len());
    for row in px.chunks_exact(w * 4).rev() {
        for p in row.chunks_exact(4) {
            let a = if no_alpha && (p[0] | p[1] | p[2]) != 0 { 255 } else { p[3] };
            out.extend_from_slice(&[p[0], p[1], p[2], a]);
        }
    }
    Some((w as u32, h as u32, out))
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use crate::render::tokens::{colors, typography};
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Foundation::Numerics::{Vector2, Vector3};
    use windows::System::DispatcherQueueController;
    use windows::UI::Composition::Desktop::DesktopWindowTarget;
    use windows::UI::Composition::{
        CompositionGeometricClip, CompositionRoundedRectangleGeometry, Compositor, SpriteVisual,
    };
    use windows::UI::ViewManagement::UISettings;
    use windows::Win32::Foundation::{BOOL, HWND};
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
        D2D1_FIGURE_END_CLOSED, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, ID2D1Bitmap, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext,
        ID2D1Factory1, ID2D1PathGeometry, ID2D1SolidColorBrush, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
        D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT,
    };
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
    };
    use windows::Win32::Graphics::DirectComposition::{
        DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
        DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
        DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
        DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
        DWRITE_WORD_WRAPPING_NO_WRAP,
    };
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::{
        IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_SCALING_STRETCH,
        DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    };
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, SetWindowRgn};
    use windows::Win32::Graphics::Imaging::D2D::IWICImagingFactory2;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone,
        WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
    use windows::Win32::System::WinRT::{
        CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE,
        DQTYPE_THREAD_CURRENT,
    };

    /// DWMWA_USE_HOSTBACKDROPBRUSH = 17 (verified in Nusa 1.3.4 spec).
    const DWMWA_USE_HOSTBACKDROPBRUSH: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(17);

    /// Cached DirectWrite text formats so we never allocate per frame.
    pub struct TextFormats {
        pub clock: IDWriteTextFormat,
        pub date: IDWriteTextFormat,
        pub compact_title: IDWriteTextFormat,
        pub compact_lyrics: IDWriteTextFormat,
        pub expanded_title: IDWriteTextFormat,
        pub expanded_subtitle: IDWriteTextFormat,
        pub caption: IDWriteTextFormat,
        pub caption_center: IDWriteTextFormat,
        pub caption_right: IDWriteTextFormat,
        pub hud_label: IDWriteTextFormat,
        /// Large centered numerals (timer / water amount).
        pub display: IDWriteTextFormat,
    }

    impl TextFormats {
        fn new(factory: &IDWriteFactory) -> Result<Self, String> {
            let make = |size: f32,
                        weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
                        align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT|
             -> Result<IDWriteTextFormat, String> {
                let family = HSTRING::from(typography::FONT_FAMILY);
                let locale = HSTRING::from("en-us");
                unsafe {
                    let fmt = factory
                        .CreateTextFormat(
                            PCWSTR(family.as_ptr()),
                            None,
                            weight,
                            DWRITE_FONT_STYLE_NORMAL,
                            DWRITE_FONT_STRETCH_NORMAL,
                            size,
                            PCWSTR(locale.as_ptr()),
                        )
                        .map_err(|e| format!("CreateTextFormat failed: {e}"))?;
                    let _ = fmt.SetTextAlignment(align);
                    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                    Ok(fmt)
                }
            };

            Ok(Self {
                clock: make(
                    typography::CLOCK_SIZE,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                )?,
                date: make(
                    typography::DATE_SIZE,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                )?,
                compact_title: make(
                    typography::COMPACT_TITLE_SIZE,
                    DWRITE_FONT_WEIGHT_MEDIUM,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                )?,
                compact_lyrics: make(
                    typography::COMPACT_LYRICS_SIZE,
                    DWRITE_FONT_WEIGHT_MEDIUM,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                )?,
                expanded_title: make(
                    typography::EXPANDED_TITLE_SIZE,
                    DWRITE_FONT_WEIGHT_BOLD,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                )?,
                expanded_subtitle: make(
                    typography::EXPANDED_SUBTITLE_SIZE,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                )?,
                caption: make(
                    typography::CAPTION_SIZE,
                    DWRITE_FONT_WEIGHT_MEDIUM,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                )?,
                caption_center: make(
                    typography::CAPTION_SIZE,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                )?,
                caption_right: make(
                    typography::CAPTION_SIZE,
                    DWRITE_FONT_WEIGHT_MEDIUM,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                )?,
                hud_label: make(
                    typography::HUD_LABEL_SIZE,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                )?,
                display: make(
                    typography::DISPLAY_SIZE,
                    DWRITE_FONT_WEIGHT_BOLD,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                )?,
            })
        }
    }

    /// Optional WinRT `HostBackdropBrush` frosted-glass visual clipped to the morphing pill geometry.
    struct WinRtGlassBackdrop {
        _dq_controller: DispatcherQueueController,
        _compositor: Compositor,
        _target: DesktopWindowTarget,
        sprite: SpriteVisual,
        rect_geom: CompositionRoundedRectangleGeometry,
        _clip: CompositionGeometricClip,
        visible: bool,
    }

    impl WinRtGlassBackdrop {
        fn try_create(hwnd: HWND) -> Option<Self> {
            unsafe {
                let enable = BOOL(1);
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_HOSTBACKDROPBRUSH,
                    &enable as *const BOOL as *const core::ffi::c_void,
                    std::mem::size_of::<BOOL>() as u32,
                );

                let opts = DispatcherQueueOptions {
                    dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                    threadType: DQTYPE_THREAD_CURRENT,
                    apartmentType: DQTAT_COM_NONE,
                };
                let dq_controller = CreateDispatcherQueueController(opts).ok()?;
                let compositor = Compositor::new().ok()?;
                let interop: ICompositorDesktopInterop = compositor.cast().ok()?;
                // Non-topmost target sits directly behind our topmost DComp swapchain visual.
                let target = interop.CreateDesktopWindowTarget(hwnd, false).ok()?;

                let brush = compositor.CreateHostBackdropBrush().ok()?;
                let sprite = compositor.CreateSpriteVisual().ok()?;
                sprite.SetBrush(&brush).ok()?;
                sprite.SetIsVisible(false).ok()?;

                let rect_geom = compositor.CreateRoundedRectangleGeometry().ok()?;
                let clip = compositor.CreateGeometricClipWithGeometry(&rect_geom).ok()?;
                sprite.SetClip(&clip).ok()?;
                target.SetRoot(&sprite).ok()?;

                Some(Self {
                    _dq_controller: dq_controller,
                    _compositor: compositor,
                    _target: target,
                    sprite,
                    rect_geom,
                    _clip: clip,
                    visible: false,
                })
            }
        }

        fn update(&mut self, pill: &PillRect, effective_scale: f32, enabled: bool) {
            if !enabled {
                if self.visible {
                    let _ = self.sprite.SetIsVisible(false);
                    self.visible = false;
                }
                return;
            }
            let x = pill.left * effective_scale;
            let y = pill.top * effective_scale;
            let w = pill.width * effective_scale;
            let h = pill.height * effective_scale;
            let r = pill.corner_radius * effective_scale;

            let _ = self.sprite.SetOffset(Vector3::new(0.0, 0.0, 0.0));
            let _ = self.sprite.SetSize(Vector2::new(
                CANVAS_LOGICAL_W * effective_scale,
                CANVAS_LOGICAL_H * effective_scale,
            ));
            let _ = self.rect_geom.SetOffset(Vector2::new(x, y));
            let _ = self.rect_geom.SetSize(Vector2::new(w, h));
            let _ = self.rect_geom.SetCornerRadius(Vector2::new(r, r));
            if !self.visible {
                let _ = self.sprite.SetIsVisible(true);
                self.visible = true;
            }
        }
    }

    /// Query Windows "Transparency effects" setting (`UISettings::AdvancedEffectsEnabled`).
    pub fn windows_transparency_enabled() -> bool {
        UISettings::new()
            .and_then(|s| s.AdvancedEffectsEnabled())
            .unwrap_or(true)
    }

    pub struct NativeCompositor {
        pub hwnd: HWND,
        pub width_px: u32,
        pub height_px: u32,
        pub effective_scale: f32,
        _d3d_device: ID3D11Device,
        swap_chain: IDXGISwapChain1,
        pub d2d_factory: ID2D1Factory1,
        _d2d_device: ID2D1Device,
        pub d2d_ctx: ID2D1DeviceContext,
        target_bitmap: ID2D1Bitmap1,
        _dwrite_factory: IDWriteFactory,
        pub formats: TextFormats,
        dcomp_device: IDCompositionDevice,
        _dcomp_target: IDCompositionTarget,
        _dcomp_visual: IDCompositionVisual,
        glass_backdrop: Option<WinRtGlassBackdrop>,
        wic_factory: Option<IWICImagingFactory2>,
        cached_art_hash: Option<String>,
        cached_art_bitmap: Option<ID2D1Bitmap>,
        /// Shelf shell-icon GPU bitmaps keyed by `ShelfItem::icon_hash`.
        pub icon_bitmaps: std::collections::HashMap<String, ID2D1Bitmap>,
        last_rgn: Option<(i32, i32, i32, i32)>,
    }

    impl NativeCompositor {
        pub fn new(hwnd: HWND, width_px: u32, height_px: u32, effective_scale: f32) -> Result<Self, String> {
            unsafe {
                let w = width_px.max(1);
                let h = height_px.max(1);

                // 1. Create D3D11 device (hardware, fallback to WARP).
                let mut d3d_device: Option<ID3D11Device> = None;
                let feature_levels = [D3D_FEATURE_LEVEL_11_0];
                let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
                let res = D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    None,
                    flags,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    None,
                );
                if res.is_err() {
                    D3D11CreateDevice(
                        None,
                        D3D_DRIVER_TYPE_WARP,
                        None,
                        flags,
                        Some(&feature_levels),
                        D3D11_SDK_VERSION,
                        Some(&mut d3d_device),
                        None,
                        None,
                    )
                    .map_err(|e| format!("D3D11CreateDevice (WARP) failed: {e}"))?;
                }
                let d3d_device = d3d_device.ok_or("D3D11 device is None")?;
                let dxgi_device: IDXGIDevice = d3d_device
                    .cast()
                    .map_err(|e| format!("cast IDXGIDevice failed: {e}"))?;
                let dxgi_adapter = dxgi_device
                    .GetAdapter()
                    .map_err(|e| format!("GetAdapter failed: {e}"))?;
                let dxgi_factory: IDXGIFactory2 = dxgi_adapter
                    .GetParent()
                    .map_err(|e| format!("GetParent IDXGIFactory2 failed: {e}"))?;

                // 2. Create premultiplied-alpha composition swapchain.
                let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
                    Width: w,
                    Height: h,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                };
                let swap_chain = dxgi_factory
                    .CreateSwapChainForComposition(&dxgi_device, &sc_desc, None)
                    .map_err(|e| format!("CreateSwapChainForComposition failed: {e}"))?;

                // 3. Direct2D1 device & context.
                let d2d_factory: ID2D1Factory1 =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                        .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;
                let d2d_device = d2d_factory
                    .CreateDevice(&dxgi_device)
                    .map_err(|e| format!("D2D CreateDevice failed: {e}"))?;
                let d2d_ctx = d2d_device
                    .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                    .map_err(|e| format!("CreateDeviceContext failed: {e}"))?;

                let target_bitmap = create_target_bitmap(&d2d_ctx, &swap_chain, effective_scale)?;
                d2d_ctx.SetTarget(&target_bitmap);
                d2d_ctx.SetDpi(96.0 * effective_scale, 96.0 * effective_scale);

                // 4. DirectWrite factory & cached text formats.
                let dwrite_factory: IDWriteFactory =
                    DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                        .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;
                let formats = TextFormats::new(&dwrite_factory)?;

                // 5. WinRT HostBackdropBrush (bottom target, optional).
                let glass_backdrop = WinRtGlassBackdrop::try_create(hwnd);

                // 6. DirectComposition visual tree (top target for crisp D2D swapchain).
                let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)
                    .map_err(|e| format!("DCompositionCreateDevice failed: {e}"))?;
                let dcomp_target = dcomp_device
                    .CreateTargetForHwnd(hwnd, true)
                    .map_err(|e| format!("CreateTargetForHwnd failed: {e}"))?;
                let dcomp_visual = dcomp_device
                    .CreateVisual()
                    .map_err(|e| format!("CreateVisual failed: {e}"))?;
                dcomp_visual
                    .SetContent(&swap_chain)
                    .map_err(|e| format!("SetContent failed: {e}"))?;
                dcomp_target
                    .SetRoot(&dcomp_visual)
                    .map_err(|e| format!("SetRoot failed: {e}"))?;
                dcomp_device
                    .Commit()
                    .map_err(|e| format!("DComp Commit failed: {e}"))?;

                // 7. WIC factory for album art decoding.
                let wic_factory: Option<IWICImagingFactory2> =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok();

                Ok(Self {
                    hwnd,
                    width_px: w,
                    height_px: h,
                    effective_scale,
                    _d3d_device: d3d_device,
                    swap_chain,
                    d2d_factory,
                    _d2d_device: d2d_device,
                    d2d_ctx,
                    target_bitmap,
                    _dwrite_factory: dwrite_factory,
                    formats,
                    dcomp_device,
                    _dcomp_target: dcomp_target,
                    _dcomp_visual: dcomp_visual,
                    glass_backdrop,
                    wic_factory,
                    cached_art_hash: None,
                    cached_art_bitmap: None,
                    icon_bitmaps: std::collections::HashMap::new(),
                    last_rgn: None,
                })
            }
        }

        /// Resize swapchain and D2D target bitmap when monitor DPI or notch scale changes.
        pub fn resize(&mut self, width_px: u32, height_px: u32, effective_scale: f32) -> Result<(), String> {
            let w = width_px.max(1);
            let h = height_px.max(1);
            if w == self.width_px && h == self.height_px && (effective_scale - self.effective_scale).abs() < 0.001 {
                return Ok(());
            }
            unsafe {
                self.d2d_ctx.SetTarget(None);
                // Release old bitmap reference before ResizeBuffers.
                let _ = &self.target_bitmap;
                self.swap_chain
                    .ResizeBuffers(0, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, windows::Win32::Graphics::Dxgi::DXGI_SWAP_CHAIN_FLAG(0))
                    .map_err(|e| format!("ResizeBuffers failed: {e}"))?;
                self.target_bitmap = create_target_bitmap(&self.d2d_ctx, &self.swap_chain, effective_scale)?;
                self.d2d_ctx.SetTarget(&self.target_bitmap);
                self.d2d_ctx.SetDpi(96.0 * effective_scale, 96.0 * effective_scale);
                self.width_px = w;
                self.height_px = h;
                self.effective_scale = effective_scale;
                self.last_rgn = None;
                let _ = self.dcomp_device.Commit();
            }
            Ok(())
        }

        /// Update Win32 `SetWindowRgn` so everything outside the active pill is 100% hardware click-through.
        pub fn update_hit_region(&mut self, pill: &PillRect) {
            let next = pill.physical_rgn_rect(self.effective_scale);
            if self.last_rgn == Some(next) {
                return;
            }
            self.last_rgn = Some(next);
            unsafe {
                let hrgn = CreateRectRgn(next.0, next.1, next.2, next.3);
                if !hrgn.is_invalid() {
                    // Ownership of hrgn transfers to the OS on success.
                    let _ = SetWindowRgn(self.hwnd, hrgn, false);
                }
            }
        }

        /// Update WinRT `HostBackdropBrush` clip and return true if live frosted glass is active.
        pub fn update_glass_backdrop(&mut self, pill: &PillRect, want_glass: bool) -> bool {
            if let Some(ref mut backdrop) = self.glass_backdrop {
                backdrop.update(pill, self.effective_scale, want_glass);
                want_glass
            } else {
                false
            }
        }

        /// Decode & cache SMTC album art bytes into a GPU `ID2D1Bitmap` via WIC.
        pub fn resolve_album_art(&mut self, art_hash: Option<&str>, bytes: Option<&[u8]>) -> Option<ID2D1Bitmap> {
            let hash = art_hash?;
            if self.cached_art_hash.as_deref() == Some(hash) {
                return self.cached_art_bitmap.clone();
            }
            let raw = bytes?;
            let wic = self.wic_factory.as_ref()?;
            let bmp = unsafe { decode_wic_to_d2d(wic, &self.d2d_ctx, raw) }.ok()?;
            self.cached_art_hash = Some(hash.to_string());
            self.cached_art_bitmap = Some(bmp.clone());
            Some(bmp)
        }

        /// Upload the cached shell-icon BMP (`icon/<hash>`) as a D2D bitmap, once per hash.
        pub fn resolve_icon(&mut self, hash: &str, cache: &crate::platform::media::ArtCache) {
            if self.icon_bitmaps.contains_key(hash) {
                return;
            }
            let Some(asset) = cache.get(&format!("icon/{hash}")) else {
                return;
            };
            let Some((w, h, px)) = icon_bmp_to_pbgra(&asset.bytes) else {
                return;
            };
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let bmp = unsafe {
                self.d2d_ctx.CreateBitmap(
                    windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width: w, height: h },
                    Some(px.as_ptr() as *const _),
                    w * 4,
                    &props,
                )
            };
            if let Ok(b) = bmp {
                self.icon_bitmaps.insert(hash.to_string(), b.into());
            }
        }

        /// Laid-out width of `text` in logical px (used to place the text-field caret).
        pub fn text_width(&self, text: &str, fmt: &IDWriteTextFormat) -> f32 {
            let wide: Vec<u16> = text.encode_utf16().collect();
            unsafe {
                let Ok(layout) = self._dwrite_factory.CreateTextLayout(&wide, fmt, 4096.0, 64.0) else {
                    return 0.0;
                };
                let mut m = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    m.widthIncludingTrailingWhitespace
                } else {
                    0.0
                }
            }
        }

        pub fn create_brush(&self, color: D2D1_COLOR_F) -> Result<ID2D1SolidColorBrush, String> {
            unsafe {
                self.d2d_ctx
                    .CreateSolidColorBrush(&color, None)
                    .map_err(|e| format!("CreateSolidColorBrush failed: {e}"))
            }
        }

        /// Build the Classic top-attached concave-ear pill geometry (`y = 0` flush with smooth Bezier ears).
        pub fn build_classic_notch_geometry(&self, pill: &PillRect) -> Result<ID2D1PathGeometry, String> {
            unsafe {
                let geom = self
                    .d2d_factory
                    .CreatePathGeometry()
                    .map_err(|e| format!("CreatePathGeometry failed: {e}"))?;
                let sink = geom
                    .Open()
                    .map_err(|e| format!("PathGeometry::Open failed: {e}"))?;

                let ear = CLASSIC_EAR_RADIUS.min(pill.height * 0.45);
                let r = pill.corner_radius.min(pill.height * 0.5).min(pill.width * 0.35);
                let l = pill.left;
                let rt = pill.right();
                let b = pill.bottom();

                // Start at top-left outer ear point (l - ear, 0)
                sink.BeginFigure(D2D_POINT_2F { x: l - ear, y: 0.0 }, D2D1_FIGURE_BEGIN_FILLED);
                // Top-left concave ear curve into left wall
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F { x: l - ear * 0.25, y: 0.0 },
                    point2: D2D_POINT_2F { x: l, y: ear * 0.25 },
                    point3: D2D_POINT_2F { x: l, y: ear },
                });
                // Left wall down to bottom-left corner
                sink.AddLine(D2D_POINT_2F { x: l, y: b - r });
                // Bottom-left rounded corner
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F { x: l, y: b - r * 0.45 },
                    point2: D2D_POINT_2F { x: l + r * 0.45, y: b },
                    point3: D2D_POINT_2F { x: l + r, y: b },
                });
                // Bottom edge
                sink.AddLine(D2D_POINT_2F { x: rt - r, y: b });
                // Bottom-right rounded corner
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F { x: rt - r * 0.45, y: b },
                    point2: D2D_POINT_2F { x: rt, y: b - r * 0.45 },
                    point3: D2D_POINT_2F { x: rt, y: b - r },
                });
                // Right wall up to top-right ear
                sink.AddLine(D2D_POINT_2F { x: rt, y: ear });
                // Top-right concave ear curve out to (rt + ear, 0)
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F { x: rt, y: ear * 0.25 },
                    point2: D2D_POINT_2F { x: rt + ear * 0.25, y: 0.0 },
                    point3: D2D_POINT_2F { x: rt + ear, y: 0.0 },
                });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close().map_err(|e| format!("sink Close failed: {e}"))?;
                Ok(geom.into())
            }
        }

        /// Draw the pill background (obsidian or glass-tinted) + crisp 1px specular hairline border.
        pub fn draw_pill_shell(&self, pill: &PillRect, glass_active: bool, glass_tint_pct: u8) {
            unsafe {
                let fill_color = if glass_active {
                    let alpha = (glass_tint_pct as f32 / 100.0).clamp(0.25, 0.92) * 0.78;
                    colors::GLASS_TINT_BASE.with_alpha(alpha).to_d2d()
                } else {
                    colors::OBSIDIAN_SOLID.to_d2d()
                };

                let Ok(fill_brush) = self.create_brush(fill_color) else {
                    return;
                };
                let Ok(border_brush) = self.create_brush(colors::BORDER_HAIRLINE.to_d2d()) else {
                    return;
                };

                if pill.classic_attached {
                    if let Ok(geom) = self.build_classic_notch_geometry(pill) {
                        self.d2d_ctx.FillGeometry(&geom, &fill_brush, None);
                        self.d2d_ctx.DrawGeometry(&geom, &border_brush, 1.0, None);
                    }
                } else {
                    let rrect = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: pill.left,
                            top: pill.top,
                            right: pill.right(),
                            bottom: pill.bottom(),
                        },
                        radiusX: pill.corner_radius,
                        radiusY: pill.corner_radius,
                    };
                    self.d2d_ctx.FillRoundedRectangle(&rrect, &fill_brush);
                    self.d2d_ctx
                        .DrawRoundedRectangle(&rrect, &border_brush, 1.0, None);

                    // Subtle top-edge specular hairline highlight for Apple Liquid Glass depth.
                    if let Ok(spec_brush) = self.create_brush(colors::BORDER_SPECULAR_TOP.to_d2d()) {
                        let inset = pill.corner_radius.min(pill.width * 0.3);
                        self.d2d_ctx.DrawLine(
                            D2D_POINT_2F {
                                x: pill.left + inset,
                                y: pill.top + 0.75,
                            },
                            D2D_POINT_2F {
                                x: pill.right() - inset,
                                y: pill.top + 0.75,
                            },
                            &spec_brush,
                            0.75,
                            None,
                        );
                    }
                }
            }
        }

        pub fn begin_frame(&self) {
            unsafe {
                self.d2d_ctx.BeginDraw();
                self.d2d_ctx.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));
            }
        }

        pub fn end_frame(&self) -> Result<(), String> {
            unsafe {
                self.d2d_ctx
                    .EndDraw(None, None)
                    .map_err(|e| format!("EndDraw failed: {e}"))?;
                self.swap_chain
                    .Present(1, windows::Win32::Graphics::Dxgi::DXGI_PRESENT(0))
                    .ok()
                    .map_err(|e| format!("Present failed: {e}"))?;
                let _ = self.dcomp_device.Commit();
            }
            Ok(())
        }
    }

    unsafe fn create_target_bitmap(
        d2d_ctx: &ID2D1DeviceContext,
        swap_chain: &IDXGISwapChain1,
        effective_scale: f32,
    ) -> Result<ID2D1Bitmap1, String> {
        let surface: IDXGISurface = swap_chain
            .GetBuffer(0)
            .map_err(|e| format!("GetBuffer(0) failed: {e}"))?;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0 * effective_scale,
            dpiY: 96.0 * effective_scale,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        d2d_ctx
            .CreateBitmapFromDxgiSurface(&surface, Some(&props))
            .map_err(|e| format!("CreateBitmapFromDxgiSurface failed: {e}"))
    }

    unsafe fn decode_wic_to_d2d(
        wic: &IWICImagingFactory2,
        d2d_ctx: &ID2D1DeviceContext,
        bytes: &[u8],
    ) -> Result<ID2D1Bitmap, String> {
        let stream = wic
            .CreateStream()
            .map_err(|e| format!("WIC CreateStream failed: {e}"))?;
        stream
            .InitializeFromMemory(bytes)
            .map_err(|e| format!("WIC InitializeFromMemory failed: {e}"))?;
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("WIC CreateDecoderFromStream failed: {e}"))?;
        let frame = decoder
            .GetFrame(0)
            .map_err(|e| format!("WIC GetFrame failed: {e}"))?;
        let converter = wic
            .CreateFormatConverter()
            .map_err(|e| format!("WIC CreateFormatConverter failed: {e}"))?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| format!("WIC converter Initialize failed: {e}"))?;
        d2d_ctx
            .CreateBitmapFromWicBitmap(&converter, None)
            .map(|b| b.into())
            .map_err(|e| format!("CreateBitmapFromWicBitmap failed: {e}"))
    }
}

#[cfg(windows)]
pub use win_impl::{windows_transparency_enabled, NativeCompositor, TextFormats};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_rect_clamps_to_nusa_max_active_region() {
        let p = PillRect::centered(900.0, 400.0, 28.0, 10.0, false);
        assert_eq!(p.width, MAX_ACTIVE_LOGICAL_W);
        assert_eq!(p.height, MAX_ACTIVE_LOGICAL_H);
        assert!((p.left - 18.0).abs() < 0.01);

        let (l, t, r, b) = p.physical_rgn_rect(1.5);
        assert!(l >= 0 && t >= 0);
        assert!(r <= (CANVAS_LOGICAL_W * 1.5).ceil() as i32);
        assert!(b <= (CANVAS_LOGICAL_H * 1.5).ceil() as i32);
    }

    #[test]
    fn icon_bmp_flips_rows_and_fixes_alpha() {
        // 1x2 BMP, bottom-up: first stored row is the bottom pixel. Both alpha-less.
        let mut bmp = vec![0u8; 54];
        bmp[10] = 54;
        bmp[18] = 1;
        bmp[22] = 2;
        bmp[28] = 32;
        bmp.extend_from_slice(&[1, 2, 3, 0, 0, 0, 0, 0]); // bottom: colored, top: empty
        let (w, h, px) = icon_bmp_to_pbgra(&bmp).unwrap();
        assert_eq!((w, h), (1, 2));
        assert_eq!(px, vec![0, 0, 0, 0, 1, 2, 3, 255]);
        assert!(icon_bmp_to_pbgra(&bmp[..40]).is_none());
    }

    #[test]
    fn classic_pill_attaches_flush_to_top_edge() {
        let p = PillRect::centered(214.0, 36.0, 18.0, 10.0, true);
        assert_eq!(p.top, 0.0);
        assert!(p.contains_logical(370.0, 18.0));
        assert!(!p.contains_logical(10.0, 18.0));
    }
}
