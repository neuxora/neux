//! Native macOS / Liquid Glass Update Available popup window (`440x316` logical px).
//!
//! Renders a standalone Direct2D + DirectWrite + DirectComposition window with a vibrant hero
//! header, version transition pill, formatted release notes card, live streaming download progress
//! bar, and `Skip This Version` / `Later` / `Update Now` actions.

use std::cell::{Cell, RefCell};
use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex};

use serde_json::json;
use windows::core::{w, Interface, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory1, ID2D1Geometry,
    ID2D1RenderTarget, ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_GAMMA_2_2, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LAYER_OPTIONS1_NONE,
    D2D1_LAYER_PARAMETERS1, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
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
    DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIDevice3, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_PRESENT,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, InvalidateRect, MonitorFromPoint, ScreenToClient, ValidateRect, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, IsWindow, LoadCursorW,
    PostMessageW, RegisterClassW, SendMessageW, SetForegroundWindow, SetWindowPos,
    SetWindowTextW, ShowWindow,
    CS_HREDRAW, CS_VREDRAW, ICON_BIG, ICON_SMALL, IDC_ARROW, SWP_NOACTIVATE, SWP_NOZORDER,
    SW_RESTORE, SW_SHOW, WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_NCHITTEST, WM_PAINT, WM_SETICON, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOPMOST, WS_MINIMIZEBOX, WS_POPUP,
};

use crate::platform::events::{AppEvent, EventBus, TrayCommand};
use crate::render::fonts::{self, ResolvedFonts};
use crate::render::tokens::settings_d4 as D4;
use crate::render::tokens::settings_layout as L;
use crate::render::tokens::Rgba;
use crate::services::i18n::{self, Language};
use crate::services::store::SettingsStore;
use crate::services::updater::{self, ReleaseInfo};
use crate::settings_window::controls::{Fmts, Painter, Rect, SettingsPalette};

pub const POPUP_W: f32 = 440.0;
pub const POPUP_H: f32 = 316.0;
pub const HERO_H: f32 = 86.0;

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_APP_UPDATE_PROGRESS: u32 = 0x8000 + 21;
const DWMWA_USE_IMMERSIVE_DARK_MODE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);
const DWMWA_WINDOW_CORNER_PREFERENCE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(33);
const DWMWA_BORDER_COLOR: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(34);
const DWMWA_SYSTEMBACKDROP_TYPE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(38);

#[allow(dead_code)]
const DEFAULT_NOTES: &str = "Performance improvements, bug fixes, and new features.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupHit {
    Close,
    SkipVersion,
    Later,
    UpdateNow,
}

#[derive(Debug, Clone)]
enum DownloadPhase {
    Idle,
    Downloading(f32),
    Installing,
    Error(String),
}

// ---------------------------------------------------------------------------------------------
// Pure geometry, hit-testing, and release notes formatting (unit-tested)
// ---------------------------------------------------------------------------------------------

pub fn close_btn_rect() -> Rect {
    Rect::new(14.0, 12.0, 12.0, 12.0)
}

pub fn notes_card_rect() -> Rect {
    Rect::new(16.0, HERO_H + 12.0, POPUP_W - 32.0, 134.0)
}

pub fn progress_strip_rect() -> Rect {
    Rect::new(16.0, HERO_H + 152.0, POPUP_W - 32.0, 24.0)
}

pub fn skip_btn_rect() -> Rect {
    Rect::new(16.0, POPUP_H - 42.0, 128.0, 30.0)
}

pub fn later_btn_rect() -> Rect {
    Rect::new(POPUP_W - 16.0 - 110.0 - 8.0 - 70.0, POPUP_H - 42.0, 70.0, 30.0)
}

pub fn update_btn_rect() -> Rect {
    Rect::new(POPUP_W - 16.0 - 110.0, POPUP_H - 42.0, 110.0, 30.0)
}

pub fn hit_test(lx: f32, ly: f32) -> Option<PopupHit> {
    let close_hit = Rect::new(8.0, 6.0, 24.0, 24.0);
    if close_hit.contains(lx, ly) {
        return Some(PopupHit::Close);
    }
    if skip_btn_rect().contains(lx, ly) {
        return Some(PopupHit::SkipVersion);
    }
    if later_btn_rect().contains(lx, ly) {
        return Some(PopupHit::Later);
    }
    if update_btn_rect().contains(lx, ly) {
        return Some(PopupHit::UpdateNow);
    }
    None
}

/// Clean markdown release notes into up to 5 concise display lines.
#[allow(dead_code)]
pub fn format_release_notes(body: &str) -> Vec<String> {
    format_release_notes_in(body, Language::En)
}

pub fn format_release_notes_in(body: &str, lang: Language) -> Vec<String> {
    let mut lines = Vec::new();
    for raw in body.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with("```") || trimmed.starts_with("---") {
            continue;
        }
        let cleaned = trimmed
            .trim_start_matches('#')
            .trim_start_matches(|c: char| c == '-' || c == '*' || c == '•' || c.is_whitespace())
            .replace("**", "")
            .replace('`', "");
        let cleaned = cleaned.trim();
        if cleaned.is_empty() {
            continue;
        }
        let formatted = if trimmed.starts_with('-') || trimmed.starts_with('*') || trimmed.starts_with('•') {
            format!("\u{2022} {cleaned}")
        } else {
            cleaned.to_string()
        };
        let truncated = if formatted.chars().count() > 64 {
            let mut s: String = formatted.chars().take(63).collect();
            s.push('\u{2026}');
            s
        } else {
            formatted
        };
        lines.push(truncated);
        if lines.len() >= 5 {
            break;
        }
    }
    if lines.is_empty() {
        lines.push(i18n::strings(lang).update_default_notes.to_string());
    }
    lines
}

// ---------------------------------------------------------------------------------------------
// Graphics & Window State
// ---------------------------------------------------------------------------------------------

struct PopupGfx {
    _d3d: ID3D11Device,
    swap: IDXGISwapChain1,
    ctx: ID2D1DeviceContext,
    target: Option<ID2D1Bitmap1>,
    dcomp: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    factory: ID2D1Factory1,
    brush: ID2D1SolidColorBrush,
    stroke: windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle,
    dw: IDWriteFactory,
    text_cache: std::cell::RefCell<crate::settings_window::controls::SettingsTextCache>,
    _fonts: ResolvedFonts,
    fmts: Fmts,
    logo: Option<ID2D1Bitmap>,
}

unsafe fn create_target_bitmap(
    ctx: &ID2D1DeviceContext,
    swap: &IDXGISwapChain1,
    scale: f32,
) -> Result<ID2D1Bitmap1, String> {
    let surface: IDXGISurface = swap
        .GetBuffer(0)
        .map_err(|e| format!("GetBuffer(0) failed: {e}"))?;
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0 * scale,
        dpiY: 96.0 * scale,
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        ..Default::default()
    };
    ctx.CreateBitmapFromDxgiSurface(&surface, Some(&props))
        .map_err(|e| format!("CreateBitmapFromDxgiSurface failed: {e}"))
}

impl PopupGfx {
    fn new(hwnd: HWND, w_px: u32, h_px: u32, scale: f32) -> Result<Self, String> {
        unsafe {
            let (w, h) = (w_px.max(1), h_px.max(1));
            let mut dev: Option<ID3D11Device> = None;
            let levels = [D3D_FEATURE_LEVEL_11_0];
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            if D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                flags,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                None,
            )
            .is_err()
            {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    None,
                    flags,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut dev),
                    None,
                    None,
                )
                .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;
            }
            let d3d = dev.ok_or("D3D11 device is None")?;
            let dxgi: IDXGIDevice = d3d.cast().map_err(|e| format!("IDXGIDevice cast: {e}"))?;
            let adapter = dxgi.GetAdapter().map_err(|e| format!("GetAdapter: {e}"))?;
            let factory: IDXGIFactory2 =
                adapter.GetParent().map_err(|e| format!("GetParent: {e}"))?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w,
                Height: h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swap = factory
                .CreateSwapChainForComposition(&dxgi, &desc, None)
                .map_err(|e| format!("CreateSwapChainForComposition: {e}"))?;

            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory: {e}"))?;
            let d2d_dev = d2d_factory
                .CreateDevice(&dxgi)
                .map_err(|e| format!("D2D CreateDevice: {e}"))?;
            let ctx = d2d_dev
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .map_err(|e| format!("CreateDeviceContext: {e}"))?;
            let target = create_target_bitmap(&ctx, &swap, scale)?;
            ctx.SetTarget(&target);
            ctx.SetDpi(96.0 * scale, 96.0 * scale);
            let brush = ctx
                .CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None)
                .map_err(|e| format!("CreateSolidColorBrush: {e}"))?;
            let stroke = d2d_factory
                .CreateStrokeStyle(
                    &windows::Win32::Graphics::Direct2D::D2D1_STROKE_STYLE_PROPERTIES1 {
                        startCap: windows::Win32::Graphics::Direct2D::D2D1_CAP_STYLE_ROUND,
                        endCap: windows::Win32::Graphics::Direct2D::D2D1_CAP_STYLE_ROUND,
                        dashCap: windows::Win32::Graphics::Direct2D::D2D1_CAP_STYLE_ROUND,
                        lineJoin: windows::Win32::Graphics::Direct2D::D2D1_LINE_JOIN_ROUND,
                        miterLimit: 10.0,
                        dashStyle: windows::Win32::Graphics::Direct2D::D2D1_DASH_STYLE_SOLID,
                        dashOffset: 0.0,
                        transformType: windows::Win32::Graphics::Direct2D::D2D1_STROKE_TRANSFORM_TYPE_NORMAL,
                    },
                    None,
                )
                .map_err(|e| format!("CreateStrokeStyle: {e}"))?
                .cast::<windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>()
                .map_err(|e| format!("cast stroke: {e}"))?;

            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory: {e}"))?;
            let fonts = fonts::load_app_fonts(&dw);
            let fmts = Fmts {
                label: fonts.create_text_format(&dw, L::FONT_BODY, 400, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                label_bold: fonts.create_text_format(&dw, 15.0, 600, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                label_right: fonts.create_text_format(&dw, L::FONT_BODY, 400, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
                label_center: fonts.create_text_format(&dw, 12.5, 500, DWRITE_TEXT_ALIGNMENT_CENTER)?,
                small: fonts.create_text_format(&dw, 11.5, 400, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                small_right: fonts.create_text_format(&dw, 11.5, 400, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
                small_center: fonts.create_text_format(&dw, 11.0, 600, DWRITE_TEXT_ALIGNMENT_CENTER)?,
                group_header: fonts.create_text_format(&dw, 10.5, 600, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                title: fonts.create_text_format(&dw, 17.5, 700, DWRITE_TEXT_ALIGNMENT_LEADING)?,
            };

            let dcomp: IDCompositionDevice =
                DCompositionCreateDevice(&dxgi).map_err(|e| format!("DCompositionCreateDevice: {e}"))?;
            let dcomp_target = dcomp
                .CreateTargetForHwnd(hwnd, true)
                .map_err(|e| format!("CreateTargetForHwnd: {e}"))?;
            let visual = dcomp.CreateVisual().map_err(|e| format!("CreateVisual: {e}"))?;
            visual.SetContent(&swap).map_err(|e| format!("SetContent: {e}"))?;
            dcomp_target.SetRoot(&visual).map_err(|e| format!("SetRoot: {e}"))?;
            dcomp.Commit().map_err(|e| format!("Commit: {e}"))?;

            let logo = crate::render::branding::decode_neux_logo_d2d(&ctx);

            Ok(Self {
                _d3d: d3d,
                swap,
                ctx,
                target: Some(target),
                dcomp,
                _dcomp_target: dcomp_target,
                _dcomp_visual: visual,
                factory: d2d_factory,
                brush,
                stroke,
                dw,
                text_cache: std::cell::RefCell::new(crate::settings_window::controls::SettingsTextCache::new()),
                _fonts: fonts,
                fmts,
                logo,
            })
        }
    }

    fn resize(&mut self, w_px: u32, h_px: u32, scale: f32) -> Result<(), String> {
        let (w, h) = (w_px.max(1), h_px.max(1));
        unsafe {
            self.ctx.SetTarget(None);
            self.target = None;
            self.swap
                .ResizeBuffers(2, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, Default::default())
                .map_err(|e| format!("ResizeBuffers: {e}"))?;
            let target = create_target_bitmap(&self.ctx, &self.swap, scale)?;
            self.ctx.SetTarget(&target);
            self.ctx.SetDpi(96.0 * scale, 96.0 * scale);
            self.target = Some(target);
        }
        Ok(())
    }

    fn trim_on_close(&mut self) {
        unsafe {
            self.ctx.SetTarget(None);
            self.target = None;
            if let Ok(dxgi3) = self._d3d.cast::<IDXGIDevice3>() {
                dxgi3.Trim();
            }
        }
    }
}

struct PopupWin {
    hwnd: HWND,
    gfx: PopupGfx,
    info: ReleaseInfo,
    notes_lines: Vec<String>,
    store: Arc<SettingsStore>,
    bus: EventBus,
    phase: Arc<Mutex<DownloadPhase>>,
    scale: f32,
    hover: Option<PopupHit>,
    tracking: bool,
    is_light_mode: bool,
    backdrop_active: bool,
    close_requested: bool,
}

thread_local! {
    static POPUP: RefCell<Option<PopupWin>> = const { RefCell::new(None) };
    static POPUP_HWND_RAW: Cell<isize> = const { Cell::new(0) };
}

fn windows_apps_use_light_theme() -> Option<bool> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut val: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut val as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    err.is_ok().then_some(val != 0)
}

impl PopupWin {
    fn current_phase(&self) -> DownloadPhase {
        self.phase
            .lock()
            .map(|g| g.clone())
            .unwrap_or(DownloadPhase::Idle)
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, BOOL(0));
        }
    }

    fn start_download(&mut self) {
        if matches!(
            self.current_phase(),
            DownloadPhase::Downloading(_) | DownloadPhase::Installing
        ) {
            return;
        }
        if let Ok(mut g) = self.phase.lock() {
            *g = DownloadPhase::Downloading(0.0);
        }
        let info = self.info.clone();
        let phase = Arc::clone(&self.phase);
        let bus = self.bus.clone();
        let raw_hwnd = self.hwnd.0 as isize;
        let notify = move || {
            if raw_hwnd != 0 {
                unsafe {
                    let _ = PostMessageW(
                        HWND(raw_hwnd as *mut core::ffi::c_void),
                        WM_APP_UPDATE_PROGRESS,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        };

        std::thread::Builder::new()
            .name("neux-update-dl".to_string())
            .spawn(move || {
                let res = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| format!("runtime init failed: {e}"))
                    .and_then(|rt| {
                        let phase_cb = Arc::clone(&phase);
                        let notify_cb = notify;
                        rt.block_on(updater::download_and_apply_update_with_progress_async(
                            &info,
                            move |pct| {
                                if let Ok(mut g) = phase_cb.lock() {
                                    *g = DownloadPhase::Downloading(pct.clamp(0.0, 1.0));
                                }
                                notify_cb();
                            },
                        ))
                    });
                match res {
                    Ok(()) => {
                        if let Ok(mut g) = phase.lock() {
                            *g = DownloadPhase::Installing;
                        }
                        notify();
                        bus.emit(AppEvent::TrayAction(TrayCommand::Exit));
                    }
                    Err(e) => {
                        if let Ok(mut g) = phase.lock() {
                            *g = DownloadPhase::Error(e);
                        }
                        notify();
                    }
                }
            })
            .ok();
        self.invalidate();
    }

    fn on_click(&mut self, lx: f32, ly: f32) {
        let busy = matches!(
            self.current_phase(),
            DownloadPhase::Downloading(_) | DownloadPhase::Installing
        );
        match hit_test(lx, ly) {
            Some(PopupHit::Close) | Some(PopupHit::Later) => {
                if !busy {
                    self.close_requested = true;
                }
            }
            Some(PopupHit::SkipVersion) => {
                if !busy {
                    let _ = self.store.update_patch(json!({
                        "updates": { "skippedVersion": self.info.version }
                    }));
                    self.bus.emit(AppEvent::SettingsChanged);
                    self.close_requested = true;
                }
            }
            Some(PopupHit::UpdateNow) => {
                if !busy {
                    self.start_download();
                }
            }
            None => {}
        }
    }

    fn render(&self) {
        let lang = i18n::language_from_settings(&self.store.get());
        let t = i18n::strings(lang);
        let pal = if self.is_light_mode {
            SettingsPalette::light()
        } else {
            SettingsPalette::dark()
        };
        let p = Painter {
            ctx: &self.gfx.ctx,
            factory: &self.gfx.factory,
            brush: &self.gfx.brush,
            stroke: &self.gfx.stroke,
            dw: &self.gfx.dw,
            text_cache: &self.gfx.text_cache,
            f: &self.gfx.fmts,
            pal,
        };
        let clear_col = if self.backdrop_active {
            Rgba::new(0.0, 0.0, 0.0, 0.0)
        } else {
            pal.canvas_bg
        };
        unsafe {
            p.ctx.BeginDraw();
            p.ctx.Clear(Some(&clear_col.to_d2d()));
        }

        let canvas_bg = if self.backdrop_active {
            pal.canvas_glass_bg
        } else {
            pal.canvas_bg
        };
        p.fill_rr(Rect::new(0.0, 0.0, POPUP_W, POPUP_H), 0.0, canvas_bg);

        // 1. Top vibrant gradient hero header (86px).
        let hero = Rect::new(0.0, 0.0, POPUP_W, HERO_H);
        self.draw_hero_header(&p, hero);

        // 2. Release notes card in the middle.
        let card = notes_card_rect();
        let card_fill = if self.backdrop_active { pal.card_glass_bg } else { pal.card_bg };
        p.fill_rr(card, 14.0, card_fill);
        p.stroke_rr(card, 14.0, pal.card_border, 1.0);
        p.text(
            t.update_whats_new,
            Rect::new(card.x + 14.0, card.y + 10.0, card.w - 28.0, 14.0),
            &p.f.group_header,
            pal.text_dim,
        );
        for (i, line) in self.notes_lines.iter().enumerate() {
            let y = card.y + 28.0 + i as f32 * 20.0;
            p.text(
                line,
                Rect::new(card.x + 14.0, y, card.w - 28.0, 18.0),
                &p.f.small,
                pal.text_primary,
            );
        }

        // 3. Live download progress bar + status line.
        let strip = progress_strip_rect();
        let phase = self.current_phase();
        match &phase {
            DownloadPhase::Idle => {
                p.text(
                    t.update_ready,
                    strip,
                    &p.f.small,
                    pal.text_dim,
                );
            }
            DownloadPhase::Downloading(pct) => {
                let p_int = (pct * 100.0).round().clamp(0.0, 100.0) as u32;
                let msg = if p_int >= 100 {
                    t.update_installing_restarting.to_string()
                } else {
                    i18n::format(t.update_downloading_progress, &[&self.info.version, &p_int])
                };
                p.text(&msg, Rect::new(strip.x, strip.y, strip.w, 14.0), &p.f.small, pal.text_primary);
                let track = Rect::new(strip.x, strip.y + 16.0, strip.w, 6.0);
                p.fill_rr(track, 3.0, pal.toggle_off);
                let fw = (track.w * pct.clamp(0.04, 1.0)).max(6.0);
                p.fill_rr(Rect::new(track.x, track.y, fw, track.h), 3.0, L::ACCENT);
            }
            DownloadPhase::Installing => {
                p.text(
                    t.update_installing_restarting,
                    Rect::new(strip.x, strip.y, strip.w, 14.0),
                    &p.f.small,
                    D4::TOGGLE_ON,
                );
                let track = Rect::new(strip.x, strip.y + 16.0, strip.w, 6.0);
                p.fill_rr(track, 3.0, D4::TOGGLE_ON);
            }
            DownloadPhase::Error(err) => {
                let short = if err.chars().count() > 62 {
                    let mut s: String = err.chars().take(61).collect();
                    s.push('\u{2026}');
                    s
                } else {
                    err.clone()
                };
                p.text(&short, strip, &p.f.small, L::DANGER);
            }
        }

        // 4. Bottom action bar.
        let busy = matches!(phase, DownloadPhase::Downloading(_) | DownloadPhase::Installing);
        p.button(
            skip_btn_rect(),
            t.update_skip_version,
            !busy && self.hover == Some(PopupHit::SkipVersion),
            false,
            false,
        );
        p.button(
            later_btn_rect(),
            t.update_later,
            !busy && self.hover == Some(PopupHit::Later),
            false,
            false,
        );
        let primary_label = match phase {
            DownloadPhase::Downloading(_) => t.update_downloading,
            DownloadPhase::Installing => t.update_restarting,
            DownloadPhase::Error(_) => t.update_retry,
            DownloadPhase::Idle => t.update_now,
        };
        p.button(
            update_btn_rect(),
            primary_label,
            !busy && self.hover == Some(PopupHit::UpdateNow),
            true,
            false,
        );

        unsafe {
            let _ = p.ctx.EndDraw(None, None);
            #[cfg(test)]
            crate::render::snapshot::grab(&p.ctx);
            let _ = self.gfx.swap.Present(0, DXGI_PRESENT(0));
            let _ = self.gfx.dcomp.Commit();
        }
    }

    fn draw_hero_header(&self, p: &Painter, area: Rect) {
        let rr = D2D1_ROUNDED_RECT {
            rect: area.to_d2d(),
            radiusX: 0.0,
            radiusY: 0.0,
        };
        let mut clipped = false;
        unsafe {
            if let Ok(clip_geom) = p.factory.CreateRoundedRectangleGeometry(&rr) {
                let geom: ID2D1Geometry = clip_geom.into();
                let params = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: area.to_d2d(),
                    geometricMask: ManuallyDrop::new(Some(geom)),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: 1.0,
                    opacityBrush: ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                p.ctx.PushLayer(&params, None);
                let _ = ManuallyDrop::into_inner(params.geometricMask);
                let _ = ManuallyDrop::into_inner(params.opacityBrush);
                clipped = true;
            }
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: Rgba::hex(0x0F172A, 1.0).to_d2d() },
                D2D1_GRADIENT_STOP { position: 0.45, color: Rgba::hex(0x312E81, 1.0).to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: Rgba::hex(0x1D4ED8, 1.0).to_d2d() },
            ];
            if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                p.ctx,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    endPoint: D2D_POINT_2F { x: area.w, y: area.h },
                };
                if let Ok(grad) = p.ctx.CreateLinearGradientBrush(&props, None, &coll) {
                    p.ctx.FillRectangle(&area.to_d2d(), &grad);
                }
            }
            let orb_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: Rgba::hex(0x38BDF8, 0.50).to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: Rgba::hex(0x38BDF8, 0.0).to_d2d() },
            ];
            if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                p.ctx,
                &orb_stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F { x: area.w * 0.82, y: area.h * 0.25 },
                    gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    radiusX: 160.0,
                    radiusY: 80.0,
                };
                if let Ok(rad) = p.ctx.CreateRadialGradientBrush(&props, None, &coll) {
                    p.ctx.FillRectangle(&area.to_d2d(), &rad);
                }
            }
        }

        // Close traffic-light dot top-left.
        let cr = close_btn_rect();
        let (cx, cy) = (cr.x + cr.w * 0.5, cr.y + cr.h * 0.5);
        p.fill_circle(cx, cy, 6.0, D4::TRAFFIC_CLOSE);
        p.stroke_rr(cr, 6.0, Rgba::hex(0x000000, 0.24), 0.75);
        if self.hover == Some(PopupHit::Close) {
            let g = Rgba::hex(0x4D0000, 0.85);
            p.line(cx - 2.5, cy - 2.5, cx + 2.5, cy + 2.5, g, 1.3);
            p.line(cx - 2.5, cy + 2.5, cx + 2.5, cy - 2.5, g, 1.3);
        }

        // Neux squircle logo badge.
        let logo_r = Rect::new(36.0, 22.0, 44.0, 44.0);
        if let Some(bmp) = self.gfx.logo.as_ref() {
            unsafe {
                p.ctx.DrawBitmap(
                    bmp,
                    Some(&logo_r.to_d2d()),
                    1.0,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
            }
        } else {
            p.fill_rr(logo_r, 11.0, Rgba::hex(0x0A84FF, 0.92));
        }

        // Title + Version transition pill (`v1.2.0 → v1.2.1`).
        let lang = i18n::language_from_settings(&self.store.get());
        p.text(
            i18n::strings(lang).update_title,
            Rect::new(94.0, 20.0, POPUP_W - 110.0, 24.0),
            &p.f.title,
            Rgba::hex(0xFFFFFF, 0.98),
        );
        let beta = if self.info.prerelease { " (Beta)" } else { "" };
        let ver_label = format!(
            "v{} \u{2192} v{}{beta}",
            env!("CARGO_PKG_VERSION"),
            self.info.version
        );
        let pill_w = (ver_label.len() as f32 * 6.8 + 20.0).clamp(112.0, 210.0);
        let pill = Rect::new(94.0, 48.0, pill_w, 21.0);
        p.fill_rr(pill, 10.5, Rgba::hex(0x000000, 0.40));
        p.stroke_rr(pill, 10.5, Rgba::hex(0xFFFFFF, 0.24), 0.75);
        p.text(&ver_label, pill, &p.f.small_center, Rgba::hex(0xFFFFFF, 0.96));

        p.line(0.0, area.h - 0.5, area.w, area.h - 0.5, Rgba::hex(0xFFFFFF, 0.14), 1.0);
        if clipped {
            unsafe { p.ctx.PopLayer() };
        }
    }
}

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32)
}

/// Open the native Update Available popup window, or bring it to the foreground if already open.
pub fn open_or_focus(info: ReleaseInfo, store: Arc<SettingsStore>, bus: EventBus) {
    let existing = POPUP_HWND_RAW.with(|c| c.get());
    if existing != 0 {
        let hwnd = HWND(existing as *mut core::ffi::c_void);
        if unsafe { IsWindow(hwnd) }.as_bool() {
            POPUP.with(|cell| {
                if let Ok(mut b) = cell.try_borrow_mut() {
                    if let Some(w) = b.as_mut() {
                        if matches!(w.current_phase(), DownloadPhase::Idle | DownloadPhase::Error(_)) {
                            let lang = i18n::language_from_settings(&w.store.get());
                            w.notes_lines = format_release_notes_in(&info.body, lang);
                            w.info = info;
                        }
                        w.invalidate();
                    }
                }
            });
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
            return;
        }
        POPUP_HWND_RAW.with(|c| c.set(0));
    }

    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("NeuxUpdatePopupWindow");
        let icon_big = crate::render::branding::load_app_icon(32);
        let icon_small = crate::render::branding::load_app_icon(16);
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: icon_big,
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let scale = dx.max(96) as f32 / 96.0;
        let (w_px, h_px) = ((POPUP_W * scale).round() as i32, (POPUP_H * scale).round() as i32);
        let work = mi.rcWork;
        let x = work.left + ((work.right - work.left) - w_px).max(0) / 2;
        let y = work.top + ((work.bottom - work.top) - h_px).max(0) / 2;

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW | WS_EX_TOPMOST,
            class_name,
            w!("Neux Update Available"),
            WS_POPUP | WS_MINIMIZEBOX,
            x,
            y,
            w_px,
            h_px,
            None,
            None,
            hinstance,
            None,
        ) else {
            return;
        };

        let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(icon_small.0 as isize));
        let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(icon_big.0 as isize));

        let cur = store.get();
        let win_light = windows_apps_use_light_theme();
        let is_light_mode = (cur.general.follow_windows_theme && win_light == Some(true))
            || cur.appearance.theme_id == "frost";
        let dark_mode: i32 = if is_light_mode { 0 } else { 1 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_mode as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let pref: i32 = 2; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let border_col: u32 = if is_light_mode { 0x00D1D1D6 } else { 0x002E2E32 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border_col as *const u32 as *const core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let backdrop_type: i32 = 3; // DWMSBT_TRANSIENTWINDOW
        let backdrop_active = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop_type as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        )
        .is_ok();

        let dpi = GetDpiForWindow(hwnd).max(96);
        let scale = dpi as f32 / 96.0;
        let (w_px, h_px) = ((POPUP_W * scale).round() as i32, (POPUP_H * scale).round() as i32);
        let x = work.left + ((work.right - work.left) - w_px).max(0) / 2;
        let y = work.top + ((work.bottom - work.top) - h_px).max(0) / 2;
        let _ = SetWindowPos(hwnd, None, x, y, w_px, h_px, SWP_NOZORDER | SWP_NOACTIVATE);

        let Ok(gfx) = PopupGfx::new(hwnd, w_px as u32, h_px as u32, scale) else {
            let _ = DestroyWindow(hwnd);
            return;
        };

        let lang = i18n::language_from_settings(&cur);
        let notes_lines = format_release_notes_in(&info.body, lang);
        let title_wide: Vec<u16> = i18n::strings(lang)
            .update_window_title
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let _ = SetWindowTextW(hwnd, PCWSTR(title_wide.as_ptr()));
        let win = PopupWin {
            hwnd,
            gfx,
            info,
            notes_lines,
            store,
            bus,
            phase: Arc::new(Mutex::new(DownloadPhase::Idle)),
            scale,
            hover: None,
            tracking: false,
            is_light_mode,
            backdrop_active,
            close_requested: false,
        };
        POPUP.with(|c| *c.borrow_mut() = Some(win));
        POPUP_HWND_RAW.with(|c| c.set(hwnd.0 as isize));

        if cfg!(not(test)) {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        let _ = InvalidateRect(hwnd, None, BOOL(0));
    }
}

#[cfg(test)]
pub(crate) fn render_for_test() {
    POPUP.with(|c| c.borrow().as_ref().expect("update popup is open").render());
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        POPUP.with(|c| {
            if let Ok(mut b) = c.try_borrow_mut() {
                if let Some(w) = b.as_mut() {
                    w.gfx.trim_on_close();
                }
                *b = None;
            }
        });
        POPUP_HWND_RAW.with(|c| c.set(0));
        return LRESULT(0);
    }

    let mut result: Option<LRESULT> = None;
    let mut close = false;

    POPUP.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else { return };
        let Some(w) = borrow.as_mut() else { return };
        let s = w.scale;
        match msg {
            WM_PAINT => {
                w.render();
                let _ = ValidateRect(hwnd, None);
                result = Some(LRESULT(0));
            }
            WM_NCHITTEST => {
                let mut pt = POINT {
                    x: lparam_xy(lparam).0,
                    y: lparam_xy(lparam).1,
                };
                let _ = ScreenToClient(hwnd, &mut pt);
                let (lx, ly) = (pt.x as f32 / s, pt.y as f32 / s);
                let on_close = hit_test(lx, ly) == Some(PopupHit::Close);
                result = Some(LRESULT(if ly >= 0.0 && ly < HERO_H && !on_close { 2 } else { 1 }));
            }
            WM_MOUSEMOVE => {
                let (x, y) = lparam_xy(lparam);
                if !w.tracking {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    w.tracking = true;
                }
                let next = hit_test(x as f32 / s, y as f32 / s);
                if next != w.hover {
                    w.hover = next;
                    w.invalidate();
                }
                result = Some(LRESULT(0));
            }
            WM_MOUSELEAVE => {
                w.tracking = false;
                if w.hover.take().is_some() {
                    w.invalidate();
                }
                result = Some(LRESULT(0));
            }
            WM_LBUTTONDOWN => {
                let (x, y) = lparam_xy(lparam);
                w.on_click(x as f32 / s, y as f32 / s);
                close = w.close_requested;
                result = Some(LRESULT(0));
            }
            WM_KEYDOWN => {
                if wparam.0 as u16 == VK_ESCAPE.0
                    && !matches!(
                        w.current_phase(),
                        DownloadPhase::Downloading(_) | DownloadPhase::Installing
                    )
                {
                    close = true;
                }
                result = Some(LRESULT(0));
            }
            WM_APP_UPDATE_PROGRESS => {
                if matches!(w.current_phase(), DownloadPhase::Installing) {
                    close = true;
                }
                w.invalidate();
                result = Some(LRESULT(0));
            }
            WM_DPICHANGED => {
                let dpi = (wparam.0 & 0xFFFF) as u32;
                let ns = dpi.max(96) as f32 / 96.0;
                let rc = *(lparam.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    rc.left,
                    rc.top,
                    rc.right - rc.left,
                    rc.bottom - rc.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let _ = w.gfx.resize(
                    (POPUP_W * ns).round() as u32,
                    (POPUP_H * ns).round() as u32,
                    ns,
                );
                w.scale = ns;
                w.invalidate();
                result = Some(LRESULT(0));
            }
            _ => {}
        }
    });

    if close {
        let _ = DestroyWindow(hwnd);
    }
    match result {
        Some(r) => r,
        None => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_layout_bounds_and_hit_testing() {
        let skip = skip_btn_rect();
        let later = later_btn_rect();
        let update = update_btn_rect();
        let notes = notes_card_rect();
        let strip = progress_strip_rect();

        assert!(notes.bottom() < strip.y);
        assert!(strip.bottom() < skip.y);
        assert!(skip.right() < later.x);
        assert!(later.right() < update.x);
        assert!(update.right() <= POPUP_W);
        assert!(update.bottom() <= POPUP_H);

        assert_eq!(hit_test(16.0, 16.0), Some(PopupHit::Close));
        assert_eq!(hit_test(skip.x + 10.0, skip.y + 10.0), Some(PopupHit::SkipVersion));
        assert_eq!(hit_test(later.x + 10.0, later.y + 10.0), Some(PopupHit::Later));
        assert_eq!(hit_test(update.x + 10.0, update.y + 10.0), Some(PopupHit::UpdateNow));
        assert_eq!(hit_test(POPUP_W * 0.5, notes.y + 20.0), None);
    }

    #[test]
    fn format_release_notes_cleans_markdown_and_falls_back() {
        assert_eq!(format_release_notes("   \n  "), vec![DEFAULT_NOTES.to_string()]);
        let md = "## Highlights\n- **Faster** Liquid Glass Dock\n* Fixed `auto-update` relaunch\n---\n- Line 4\n- Line 5\n- Line 6 ignored";
        let lines = format_release_notes(md);
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0], "Highlights");
        assert_eq!(lines[1], "\u{2022} Faster Liquid Glass Dock");
        assert_eq!(lines[2], "\u{2022} Fixed auto-update relaunch");
    }

    #[test]
    fn release_notes_fallback_and_labels_follow_language() {
        assert_eq!(
            format_release_notes_in("   \n  ", Language::Id),
            vec!["Peningkatan performa, perbaikan bug, dan fitur baru.".to_string()]
        );
        assert_eq!(
            format_release_notes_in("   \n  ", Language::En),
            vec![DEFAULT_NOTES.to_string()]
        );
        assert_eq!(i18n::strings(Language::Id).update_now, "Perbarui");
        assert_eq!(i18n::strings(Language::Id).update_skip_version, "Lewati Versi Ini");
    }
}
